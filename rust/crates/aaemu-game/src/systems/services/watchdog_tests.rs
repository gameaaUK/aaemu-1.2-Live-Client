//! `systems::services::watchdog`: the decision table, the config, and the 2026-11-29 stall
//! shape (every Tokio worker blocked on a lock another thread holds) ending in a report and
//! an exit instead of hours of silence.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::watchdog::*;

const S: fn(u64) -> Duration = Duration::from_secs;

#[test]
fn defaults_report_after_a_minute_and_exit_after_five() {
    let cfg = WatchdogConfig::default();
    assert_eq!(cfg.report_after_seconds, 60);
    assert_eq!(cfg.exit_after_seconds, 300);
    let cfg: WatchdogConfig =
        serde_json::from_str(r#"{"reportafterseconds": "30", "exitafterseconds": 0}"#).unwrap();
    assert_eq!(cfg.report_after_seconds, 30);
    assert_eq!(cfg.exit_after_seconds, 0);
}

#[test]
fn zero_report_threshold_turns_the_watchdog_off() {
    let cfg = WatchdogConfig {
        report_after_seconds: 0,
        exit_after_seconds: 300,
    };
    assert!(Monitor::new(&cfg).is_none());
}

#[test]
fn a_stall_is_reported_once_then_exits() {
    let mut m = Monitor::new(&WatchdogConfig::default()).unwrap();
    assert_eq!(m.step(S(1), false), Verdict::Healthy);
    assert_eq!(m.step(S(59), false), Verdict::Healthy);
    assert_eq!(m.step(S(60), false), Verdict::Stalled);
    assert_eq!(m.step(S(120), false), Verdict::Healthy, "reported once");
    assert_eq!(m.step(S(299), false), Verdict::Healthy);
    assert_eq!(m.step(S(300), false), Verdict::Exit(ExitReason::Stalled));
}

#[test]
fn a_slow_tick_that_recovers_is_not_an_exit() {
    let mut m = Monitor::new(&WatchdogConfig::default()).unwrap();
    assert_eq!(m.step(S(61), false), Verdict::Stalled);
    assert_eq!(m.step(S(0), false), Verdict::Recovered);
    assert_eq!(m.step(S(1), false), Verdict::Healthy);
    assert_eq!(
        m.step(S(60), false),
        Verdict::Stalled,
        "a new stall is reported again"
    );
}

#[test]
fn report_only_never_exits_on_silence() {
    let mut m = Monitor::new(&WatchdogConfig {
        report_after_seconds: 60,
        exit_after_seconds: 0,
    })
    .unwrap();
    assert_eq!(m.step(S(60), false), Verdict::Stalled);
    assert_eq!(m.step(S(100_000), false), Verdict::Healthy);
}

#[test]
fn exit_threshold_below_the_report_threshold_still_reports_first() {
    let mut m = Monitor::new(&WatchdogConfig {
        report_after_seconds: 60,
        exit_after_seconds: 10,
    })
    .unwrap();
    assert_eq!(m.step(S(30), false), Verdict::Healthy);
    assert_eq!(m.step(S(60), false), Verdict::Exit(ExitReason::Stalled));
}

/// The 2026-11-29 server ignored Ctrl+C: its handler is a task on the wedged runtime.
#[test]
fn ctrl_c_on_a_silent_runtime_exits_after_the_grace() {
    let mut m = Monitor::new(&WatchdogConfig::default()).unwrap();
    // A healthy runtime keeps beating through its graceful shutdown.
    assert_eq!(m.step(S(1), true), Verdict::Healthy);
    assert_eq!(
        m.step(CTRL_GRACE, true),
        Verdict::Exit(ExitReason::ShutdownWhileStalled)
    );
}

#[test]
fn heartbeat_measures_the_silence_since_the_last_beat() {
    let hb = Heartbeat::new();
    hb.beat();
    assert!(hb.silent_for() < Duration::from_millis(500));
    std::thread::sleep(Duration::from_millis(60));
    assert!(hb.silent_for() >= Duration::from_millis(50));
    hb.beat();
    assert!(hb.silent_for() < Duration::from_millis(50));
}

#[derive(Debug, PartialEq)]
enum Event {
    Stalled,
    Recovered,
    Exit(ExitReason),
}

struct Recorder(mpsc::Sender<Event>);

impl StallSink for Recorder {
    fn stalled(&mut self, _silent: Duration) {
        let _ = self.0.send(Event::Stalled);
    }
    fn recovered(&mut self, _silent: Duration) {
        let _ = self.0.send(Event::Recovered);
    }
    fn exit(&mut self, reason: ExitReason, _silent: Duration) {
        let _ = self.0.send(Event::Exit(reason));
    }
}

fn never() -> bool {
    false
}

/// The incident shape: a lock is held by a thread that never lets go, every Tokio worker ends
/// up waiting for it, and only threads outside the runtime still run. The pulse stops, the
/// watchdog thread reports the stall and then exits instead of waiting forever.
#[test]
fn every_worker_blocked_on_a_held_lock_is_reported_and_exits() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let heartbeat = Arc::new(Heartbeat::new());
    heartbeat.beat();
    let (tx, rx) = mpsc::channel();
    let _monitor = spawn_monitor(
        Monitor::with_thresholds(Duration::from_millis(300), Some(Duration::from_millis(900))),
        heartbeat.clone(),
        Recorder(tx),
        never,
        Duration::from_millis(20),
    )
    .unwrap();
    let wedge = Arc::new(Mutex::new(()));
    {
        let _enter = rt.enter();
        spawn_pulse(heartbeat.clone(), Duration::from_millis(20), || true);
    }
    // Healthy first: no event while the pulse beats.
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

    let held = wedge.lock().unwrap();
    for _ in 0..2 {
        let wedge = wedge.clone();
        rt.spawn(async move {
            // A synchronous lock wait on a worker, as in the packet / AI paths.
            let _g = wedge.lock().unwrap();
        });
    }
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stalled
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Exit(ExitReason::Stalled)
    );
    drop(held);
    rt.shutdown_timeout(Duration::from_secs(5));
}

/// A wedged world grid stops the pulse even while workers are free: the probe takes the lock
/// that every visibility update and broadcast takes.
#[test]
fn a_wedged_probe_lock_stops_the_pulse() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let heartbeat = Arc::new(Heartbeat::new());
    heartbeat.beat();
    let grid = Arc::new(Mutex::new(()));
    let probe_grid = grid.clone();
    {
        let _enter = rt.enter();
        spawn_pulse(heartbeat.clone(), Duration::from_millis(10), move || {
            drop(probe_grid.lock().unwrap());
            true
        });
    }
    std::thread::sleep(Duration::from_millis(100));
    assert!(heartbeat.silent_for() < Duration::from_millis(100));
    let held = grid.lock().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(heartbeat.silent_for() >= Duration::from_millis(250));
    drop(held);
    std::thread::sleep(Duration::from_millis(100));
    assert!(heartbeat.silent_for() < Duration::from_millis(100));
    rt.shutdown_timeout(Duration::from_secs(5));
}
