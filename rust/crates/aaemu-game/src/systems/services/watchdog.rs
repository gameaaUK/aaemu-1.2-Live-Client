//! Game-loop stall watchdog (Rust only; the 1.2 C# server has none).
//!
//! On 2026-11-29 a lock cycle wedged every Tokio worker of a local game server for 2.5 hours:
//! only the physics thread kept logging, the sessions filled their send queues until they were
//! closed at 16 MiB, the login server kept handing out the world without a world list, and the
//! process ignored Ctrl+C (its handler is a task on the wedged runtime) until it was killed.
//! Nothing recorded which locks the threads were waiting on.
//!
//! The watchdog turns such a stall into a report and an exit:
//!
//! * a pulse task on the runtime beats once a second, after taking every world's region grid
//!   (the lock every visibility update, broadcast and AI neighbour query goes through), so a
//!   wedged grid stops the beat even while some workers are still free;
//! * a plain thread (not on the runtime) watches the beat. After `Watchdog:ReportAfterSeconds`
//!   of silence it logs an error and writes every thread's stack and a minidump
//!   (`aaemu_commons::crash::report_stall`, `Logs/Crash.log` + `Logs/Crash/`); after
//!   `Watchdog:ExitAfterSeconds` it exits the process (exit code [`STALL_EXIT_CODE`]) so the
//!   login server drops the world and the server can be restarted;
//! * a Ctrl+C (or console close) that arrives while the runtime is silent exits after
//!   [`CTRL_GRACE`] instead of being ignored.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::server::GameServer;

/// Process exit code of a watchdog exit (`EX_SOFTWARE`).
pub const STALL_EXIT_CODE: i32 = 70;
/// Pulse period on the runtime.
const PULSE: Duration = Duration::from_secs(1);
/// How often the watchdog thread looks at the pulse.
const CHECK: Duration = Duration::from_millis(500);
/// Silence after a console Ctrl+C / close before the watchdog ends the process itself. A
/// healthy runtime keeps beating through the graceful shutdown.
pub const CTRL_GRACE: Duration = Duration::from_secs(10);

/// `Watchdog` (Rust only).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct WatchdogConfig {
    /// Silence of the game loop (seconds) before the stall is logged and the thread stacks and
    /// a minidump are written. `0` turns the watchdog off. The slowest healthy ticks seen under
    /// heavy load are a few seconds (AI 5.5 s, region tick 0.6 s on 2026-11-29).
    #[serde(
        rename = "reportafterseconds",
        deserialize_with = "crate::config::lenient"
    )]
    pub report_after_seconds: u64,
    /// Silence (seconds) after which the process exits with [`STALL_EXIT_CODE`]. `0` never
    /// exits (report only).
    #[serde(
        rename = "exitafterseconds",
        deserialize_with = "crate::config::lenient"
    )]
    pub exit_after_seconds: u64,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            report_after_seconds: 60,
            exit_after_seconds: 300,
        }
    }
}

/// The last beat of the pulse task.
#[derive(Debug)]
pub struct Heartbeat {
    origin: Instant,
    last_ms: AtomicU64,
}

impl Default for Heartbeat {
    fn default() -> Self {
        Self::new()
    }
}

impl Heartbeat {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            last_ms: AtomicU64::new(0),
        }
    }

    pub fn beat(&self) {
        self.last_ms
            .store(self.origin.elapsed().as_millis() as u64, Ordering::Release);
    }

    /// Time since the last beat (since creation before the first one).
    pub fn silent_for(&self) -> Duration {
        let now = self.origin.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.last_ms.load(Ordering::Acquire)))
    }
}

/// Why the watchdog ends the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// Silent for `Watchdog:ExitAfterSeconds`.
    Stalled,
    /// A console Ctrl+C / close arrived and the runtime stayed silent for [`CTRL_GRACE`].
    ShutdownWhileStalled,
}

/// What one look at the pulse decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Healthy,
    /// The silence just crossed the report threshold (once per stall).
    Stalled,
    /// The pulse came back after a reported stall.
    Recovered,
    Exit(ExitReason),
}

/// The watchdog's decision state.
#[derive(Debug)]
pub struct Monitor {
    report_after: Duration,
    exit_after: Option<Duration>,
    reported: bool,
}

impl Monitor {
    /// `None` when the watchdog is off.
    pub fn new(cfg: &WatchdogConfig) -> Option<Self> {
        (cfg.report_after_seconds > 0).then(|| {
            Self::with_thresholds(
                Duration::from_secs(cfg.report_after_seconds),
                (cfg.exit_after_seconds > 0).then(|| Duration::from_secs(cfg.exit_after_seconds)),
            )
        })
    }

    /// An exit threshold below the report threshold is raised to it: the report comes first.
    pub fn with_thresholds(report_after: Duration, exit_after: Option<Duration>) -> Self {
        Self {
            report_after,
            exit_after: exit_after.map(|exit| exit.max(report_after)),
            reported: false,
        }
    }

    pub fn step(&mut self, silent: Duration, ctrl_requested: bool) -> Verdict {
        if ctrl_requested && silent >= CTRL_GRACE {
            return Verdict::Exit(ExitReason::ShutdownWhileStalled);
        }
        if self.exit_after.is_some_and(|exit| silent >= exit) {
            return Verdict::Exit(ExitReason::Stalled);
        }
        match (silent >= self.report_after, self.reported) {
            (true, false) => {
                self.reported = true;
                Verdict::Stalled
            }
            (false, true) => {
                self.reported = false;
                Verdict::Recovered
            }
            _ => Verdict::Healthy,
        }
    }
}

/// What the watchdog does about a verdict (the process in production, a recorder in tests).
pub trait StallSink: Send + 'static {
    fn stalled(&mut self, silent: Duration);
    fn recovered(&mut self, silent: Duration);
    fn exit(&mut self, reason: ExitReason, silent: Duration);
}

/// Logs, writes the stall report and exits the process.
struct ProcessSink {
    exit_after_seconds: u64,
}

impl StallSink for ProcessSink {
    fn stalled(&mut self, silent: Duration) {
        let exit = if self.exit_after_seconds > 0 {
            format!(
                "the server exits after {} s of silence",
                self.exit_after_seconds
            )
        } else {
            "Watchdog:ExitAfterSeconds is 0, so the server keeps running".to_string()
        };
        tracing::error!(
            "Game loop stalled: no heartbeat from the async runtime for {} s (a lock cycle or a \
             blocking call holds every worker or a world grid). Writing every thread's stack \
             and a minidump to Logs/Crash.log; {exit}.",
            silent.as_secs()
        );
        let reason = format!(
            "game loop stalled: no runtime heartbeat for {} s",
            silent.as_secs()
        );
        // Symbolization can be slow (or wait on a loader lock a wedged thread holds): keep the
        // watchdog thread free to exit on time.
        let spawned = std::thread::Builder::new()
            .name("stall-report".into())
            .spawn(move || {
                let report = aaemu_commons::crash::report_stall(&reason);
                let dump = report
                    .lines()
                    .find(|l| l.starts_with("minidump: "))
                    .unwrap_or("minidump: not written");
                tracing::error!(
                    "Stall report written to Logs/Crash.log ({} lines, {dump})",
                    report.lines().count()
                );
            });
        if let Err(e) = spawned {
            tracing::error!("stall report thread: {e}");
        }
    }

    fn recovered(&mut self, silent: Duration) {
        tracing::warn!(
            "Game loop heartbeat is back after a reported stall ({} ms of silence at the last check)",
            silent.as_millis()
        );
    }

    fn exit(&mut self, reason: ExitReason, silent: Duration) {
        match reason {
            ExitReason::Stalled => tracing::error!(
                "Game loop stalled for {} s: exiting with code {STALL_EXIT_CODE} so the server can be restarted",
                silent.as_secs()
            ),
            ExitReason::ShutdownWhileStalled => tracing::error!(
                "Shutdown requested while the game loop is stalled ({} s without a heartbeat): \
                 exiting with code {STALL_EXIT_CODE} without the graceful shutdown",
                silent.as_secs()
            ),
        }
        aaemu_commons::logging::flush();
        std::process::exit(STALL_EXIT_CODE);
    }
}

/// Beats `heartbeat` every `period` on the current runtime after `probe` ran; stops when
/// `probe` returns `false` (the server is gone).
pub fn spawn_pulse(
    heartbeat: Arc<Heartbeat>,
    period: Duration,
    probe: impl Fn() -> bool + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(period);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if !probe() {
                return;
            }
            heartbeat.beat();
        }
    })
}

/// Runs `monitor` on its own thread every `period` until it decides to exit.
pub fn spawn_monitor<S: StallSink>(
    mut monitor: Monitor,
    heartbeat: Arc<Heartbeat>,
    mut sink: S,
    ctrl_requested: fn() -> bool,
    period: Duration,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("Watchdog".into())
        .spawn(move || loop {
            std::thread::sleep(period);
            let silent = heartbeat.silent_for();
            match monitor.step(silent, ctrl_requested()) {
                Verdict::Healthy => {}
                Verdict::Stalled => sink.stalled(silent),
                Verdict::Recovered => sink.recovered(silent),
                Verdict::Exit(reason) => {
                    sink.exit(reason, silent);
                    return;
                }
            }
        })
}

/// Takes every world's region grid once (the pulse probe). `false` once the server is gone.
fn probe_worlds(server: &Weak<GameServer>) -> bool {
    let Some(server) = server.upgrade() else {
        return false;
    };
    for world in server.world.worlds() {
        let _ = world.objects_in_region((0, 0));
    }
    true
}

/// Starts the pulse task (on the current runtime) and the watchdog thread. Call once, after the
/// server finished loading (the loads block the runtime for minutes by design).
pub fn start(server: &Arc<GameServer>) {
    let cfg = server.config.watchdog.clone();
    let Some(monitor) = Monitor::new(&cfg) else {
        tracing::info!("Watchdog: off (Watchdog:ReportAfterSeconds is 0)");
        return;
    };
    let heartbeat = Arc::new(Heartbeat::new());
    heartbeat.beat();
    let weak = Arc::downgrade(server);
    spawn_pulse(heartbeat.clone(), PULSE, move || probe_worlds(&weak));
    // Console handlers run last-registered first: register the runtime's Ctrl+C handler now, so
    // the observer installed next sees the event before it (and passes it on).
    #[cfg(windows)]
    let _ = tokio::signal::windows::ctrl_c();
    aaemu_commons::crash::observe_console_ctrl();
    let sink = ProcessSink {
        exit_after_seconds: cfg.exit_after_seconds,
    };
    match spawn_monitor(
        monitor,
        heartbeat,
        sink,
        aaemu_commons::crash::console_ctrl_requested,
        CHECK,
    ) {
        Ok(_) => tracing::info!(
            "Watchdog: stall report after {} s, exit after {} s (0 = never)",
            cfg.report_after_seconds,
            cfg.exit_after_seconds
        ),
        Err(e) => tracing::error!("Watchdog thread: {e}"),
    }
}
