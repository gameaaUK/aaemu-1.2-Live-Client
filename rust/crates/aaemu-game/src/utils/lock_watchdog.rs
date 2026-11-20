//! Lock watchdog for the lock domains that can form cross-domain cycles.
//!
//! C# has no equivalent (this is our addition, see `PORTING.md`). The geodata and collision
//! domains already watch their own poll-based locks; this module covers the two condvar domains
//! (`economy::operation_scope`, `npcs::spawn_lock`) whose waits park forever and were invisible
//! to the watchdogs, and it gives every trip a second witness: a `gdb` child process attaches
//! to the server and prints the backtrace of every thread, naming the lock holder directly.
//!
//! A poll loop is required because a condvar wait cannot observe its own timeout; the
//! instrumented domains report acquisition (thread hash + time) and active waiters here, and a
//! background thread flags a domain held >= 5 s with a waiter.

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug)]
pub struct WatchedLock {
    pub name: &'static str,
    /// Thread hash of the current holder, 0 = free.
    pub holder: AtomicU64,
    /// Nanos since epoch when the domain was acquired (first acquisition only).
    pub held_since_ns: AtomicU64,
    /// Threads currently waiting.
    pub waiters: AtomicU64,
    /// Address of the underlying lock (set by `watched_acquire`); used to resolve a thread's
    /// futex wait address back to a domain name when gdb cannot attach.
    pub addr: AtomicU64,
}

impl WatchedLock {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            holder: AtomicU64::new(0),
            held_since_ns: AtomicU64::new(0),
            waiters: AtomicU64::new(0),
            addr: AtomicU64::new(0),
        }
    }

    pub fn note_acquired(&self, hash: u64) {
        self.holder.store(hash, Ordering::Relaxed);
        self.held_since_ns.store(now_ns(), Ordering::Relaxed);
    }

    pub fn note_released(&self) {
        self.holder.store(0, Ordering::Relaxed);
        self.held_since_ns.store(0, Ordering::Relaxed);
    }

    pub fn note_wait(&self) {
        self.waiters.fetch_add(1, Ordering::Relaxed);
    }

    pub fn note_wait_end(&self) {
        self.waiters.fetch_sub(1, Ordering::Relaxed);
    }
}

pub static OPERATION_SCOPE: WatchedLock = WatchedLock::new("economy operation scope");
pub static SPAWN_LOCK: WatchedLock = WatchedLock::new("npc spawn lock");
pub static AUCTION_LOCK: WatchedLock = WatchedLock::new("auction operation lock");
pub static SPAWNER_INNER: WatchedLock = WatchedLock::new("spawner inner lock");
pub static TEAM_LOCK: WatchedLock = WatchedLock::new("team state lock");
pub static RESPAWNS_LOCK: WatchedLock = WatchedLock::new("respawns lock");
pub static DESPAWNS_LOCK: WatchedLock = WatchedLock::new("despawns lock");
pub static LOOT_CONTAINERS_LOCK: WatchedLock = WatchedLock::new("loot containers map lock");
pub static LOOT_CONTAINER_LOCK: WatchedLock = WatchedLock::new("loot container lock");
/// Leaf domain: the team membership cache (`systems/social/team.rs`). It never acquires any
/// other lock, so `are_team_members`/`team_of` calls from paths that already hold a character
/// data guard (looting hook, chat encode, relation checks) stay safe: hang #19 was `st -> data`
/// (team path touching `p.data()`) against `data -> st` (looting hook taking the team lock).
pub static TEAM_CACHE_LOCK: WatchedLock = WatchedLock::new("team cache lock");

/// Reentrant data lock (`ReentrantState`). C# `lock` (Monitor) is reentrant per thread, and
/// several team paths re-enter the team lock through `team_of` (`broadcast` -> encode -> `team_of`,
/// `set_in_party` -> `friend`); a plain `std::Mutex` parks the same thread forever (hang #13,
/// #14). This is the faithful shape: same-thread re-entry is immediate, cross-thread waits are
/// watched. `TEAM_LOCK` is the watchdog domain; its `addr` is the futex waiters park on.
/// Order rule (hang #19): `TEAM_LOCK` before a character data guard. The team code may call
/// `p.data()` under `TEAM_LOCK`; the reverse is forbidden — paths that already hold a character
/// data guard (looting hook, chat encode, relation checks) must answer team questions through the
/// `team cache lock` leaf cache, never by acquiring `TEAM_LOCK`.
#[derive(Debug)]
pub struct ReentrantState<T> {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    data: std::cell::UnsafeCell<T>,
    domain: &'static WatchedLock,
}

// Single-owner access through `lock()`; the pattern matches the instrumented lock family.
unsafe impl<T: Sync> Sync for ReentrantState<T> {}

pub struct ReentrantStateGuard<'a, T> {
    state: &'a ReentrantState<T>,
    hash: u64,
    depth: usize,
}

impl<T> std::ops::Deref for ReentrantStateGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.state.data.get() }
    }
}

impl<T> std::ops::DerefMut for ReentrantStateGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.state.data.get() }
    }
}

impl<T> Drop for ReentrantStateGuard<'_, T> {
    fn drop(&mut self) {
        let mut owner = self.state.owner.lock().unwrap_or_else(|e| e.into_inner());
        if owner.1 > 0 {
            owner.1 -= 1;
        }
        if self.depth == 1 {
            // The first acquisition's guard: the domain truly frees.
            owner.0 = None;
            owner.1 = 0;
            self.state.domain.note_released();
            note_leave(self.hash, self.state.domain);
        }
    }
}

impl<T: Default> ReentrantState<T> {
    pub fn new(domain: &'static WatchedLock) -> Self {
        Self {
            owner: std::sync::Mutex::new((None, 0)),
            data: std::cell::UnsafeCell::new(T::default()),
            domain,
        }
    }

    pub fn lock(&self) -> ReentrantStateGuard<'_, T> {
        let me = std::thread::current().id();
        let hash = thread_hash(me);
        self.domain.addr.store(&self.owner as *const _ as u64, Ordering::Relaxed);
        let start = std::time::Instant::now();
        let mut warned = false;
        let mut waiting = false;
        loop {
            let acquired = {
                let mut owner = self.owner.lock().unwrap_or_else(|e| e.into_inner());
                if owner.0.is_none() || owner.0 == Some(me) {
                    if owner.0.is_none() {
                        self.domain.note_acquired(hash);
                        note_enter(hash, self.domain);
                    }
                    if waiting {
                        self.domain.note_wait_end();
                    }
                    owner.0 = Some(me);
                    owner.1 += 1;
                    Some(owner.1)
                } else {
                    None
                }
            };
            if let Some(depth) = acquired {
                return ReentrantStateGuard {
                    state: self,
                    hash,
                    depth,
                };
            }
            if !waiting {
                self.domain.note_wait();
                waiting = true;
            }
            let ms = start.elapsed().as_millis();
            if ms >= 2000 && !warned {
                warned = true;
                trip(self.domain, ms);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Non-blocking acquisition: `None` when another thread holds the state. Used by the team
    /// membership cache fallback — a path that may already hold a character data guard must not
    /// park on `TEAM_LOCK` (hang #19); it answers from the cache instead, or gives up.
    pub fn try_lock(&self) -> Option<ReentrantStateGuard<'_, T>> {
        let me = std::thread::current().id();
        let hash = thread_hash(me);
        let mut owner = self.owner.lock().ok()?;
        if !(owner.0.is_none() || owner.0 == Some(me)) {
            return None;
        }
        if owner.0.is_none() {
            self.domain.note_acquired(hash);
            note_enter(hash, self.domain);
        }
        owner.0 = Some(me);
        owner.1 += 1;
        let depth = owner.1;
        drop(owner);
        Some(ReentrantStateGuard {
            state: self,
            hash,
            depth,
        })
    }
}

/// A data-guard that reports its release to the watchdog (drop-time `note_leave`).
pub struct WatchedDataGuard<'a, T> {
    guard: std::sync::MutexGuard<'a, T>,
    domain: &'static WatchedLock,
    hash: u64,
}

impl<T> std::ops::Deref for WatchedDataGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> std::ops::DerefMut for WatchedDataGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

impl<T> Drop for WatchedDataGuard<'_, T> {
    fn drop(&mut self) {
        self.domain.note_released();
        note_leave(self.hash, self.domain);
    }
}

/// Polled acquisition so a cycle through `domain` trips the watchdog instead of parking
/// invisibly. Same 2 s threshold as the operation scope.
pub fn watched_acquire<'a, T>(
    mutex: &'a std::sync::Mutex<T>,
    domain: &'static WatchedLock,
) -> WatchedDataGuard<'a, T> {
    let hash = thread_hash(std::thread::current().id());
    let start = std::time::Instant::now();
    let mut warned = false;
    let mut waiting = false;
    loop {
        let acquired = match mutex.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        if let Some(guard) = acquired {
            domain.addr.store(mutex as *const _ as u64, Ordering::Relaxed);
            if waiting {
                domain.note_wait_end();
            }
            domain.note_acquired(hash);
            note_enter(hash, domain);
            return WatchedDataGuard {
                guard,
                domain,
                hash,
            };
        }
        if !waiting {
            domain.note_wait();
            waiting = true;
        }
        let ms = start.elapsed().as_millis();
        if ms >= 2000 && !warned {
            warned = true;
            trip(domain, ms);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Per-thread chain of the instrumented domains currently held. A deadlock cycle shows as one
/// thread holding two domains; the trip log prints the chain when gdb cannot attach. (Vec rather
/// than a HashMap: the static must be const-constructible.)
/// A nested acquisition also captures the acquiring backtrace once — cheap because nesting is
/// rare, and it names the call site that formed the cycle.
static CHAINS: std::sync::Mutex<Vec<(u64, i64, Vec<(&'static WatchedLock, String)>)>> =
    std::sync::Mutex::new(Vec::new());

fn gettid() -> i64 {
    unsafe { libc::syscall(libc::SYS_gettid) as i64 }
}

/// Resolves a futex wait address to an instrumented domain name (when the lock is known).
pub fn domain_for_addr(addr: u64) -> Option<&'static WatchedLock> {
    for domain in [
        &OPERATION_SCOPE,
        &SPAWN_LOCK,
        &AUCTION_LOCK,
        &SPAWNER_INNER,
        &TEAM_LOCK,
        &RESPAWNS_LOCK,
        &DESPAWNS_LOCK,
        &LOOT_CONTAINERS_LOCK,
        &LOOT_CONTAINER_LOCK,
        &TEAM_CACHE_LOCK,
    ] {
        let known = domain.addr.load(Ordering::Relaxed);
        if known != 0 && known == addr {
            return Some(domain);
        }
    }
    None
}

/// Per-character `data()` mutex addresses (registered at `Player::new`), so a trip can name
/// which character's data lock a thread is parked on without instrumenting every `data()` call.
static DATA_ADDRS: std::sync::Mutex<Option<std::collections::HashMap<u64, String>>> =
    std::sync::Mutex::new(None);

pub fn note_data_addr(addr: u64, name: &str) {
    let mut guard = DATA_ADDRS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(addr, name.to_string());
}

pub fn lookup_data_addr(addr: u64) -> Option<String> {
    DATA_ADDRS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&addr))
        .cloned()
}

/// `hash (tid): /proc/self/task/tid/syscall` line, resolved to a domain name when the futex
/// address matches an instrumented lock. Unprivileged — reads only.
pub fn thread_wait_info(hash: u64) -> String {
    let chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
    let tid = match chains.iter().find(|(h, _, _)| *h == hash) {
        Some(&(_, t, _)) if t != 0 => t,
        _ => return format!("thread {hash:x}: (no active chain)"),
    };
    drop(chains);
    let path = format!("/proc/self/task/{tid}/syscall");
    let line = match std::fs::read_to_string(&path) {
        Ok(s) => s.lines().next().unwrap_or("").to_string(),
        Err(e) => return format!("thread {hash:x} tid {tid}: syscall unreadable ({e})"),
    };
    let resolved = match line
        .split_whitespace()
        .nth(1)
        .and_then(|a| u64::from_str_radix(a, 16).ok())
    {
        Some(addr) => match domain_for_addr(addr) {
            Some(d) => Some(format!(" -> this futex is the {}", d.name)),
            None => lookup_data_addr(addr).map(|name| format!(" -> this futex is a data lock ({name})")),
        },
        None => None,
    }
    .unwrap_or_default();
    format!("thread {hash:x} tid {tid}: {line}{resolved}")
}

/// Records that `hash` entered `domain` while already holding domains.
pub fn note_enter(hash: u64, domain: &'static WatchedLock) {
    let mut chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
    let trace = match chains.iter_mut().find(|(h, _, _)| *h == hash) {
        Some(entry) => {
            if entry.2.is_empty() {
                String::new()
            } else {
                std::backtrace::Backtrace::force_capture().to_string()
            }
        }
        None => String::new(),
    };
    match chains.iter_mut().find(|(h, _, _)| *h == hash) {
        Some(entry) => entry.2.push((domain, trace)),
        None => chains.push((hash, gettid(), vec![(domain, trace)])),
    }
}

pub fn note_leave(hash: u64, domain: &'static WatchedLock) {
    let mut chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = chains.iter_mut().find(|(h, _, _)| *h == hash) {
        if entry.2.last().map(|(d, _)| *d as *const WatchedLock) == Some(domain as *const WatchedLock) {
            entry.2.pop();
        }
        if entry.2.is_empty() {
            chains.retain(|(h, _, _)| *h != hash);
        }
    }
}

pub fn chain_text(hash: u64) -> String {
    let chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
    chains
        .iter()
        .find(|(h, _, _)| *h == hash)
        .map(|(_, _, c)| {
            let names: Vec<&str> = c.iter().map(|(d, _)| d.name).collect();
            let mut s = names.join(" -> ");
            for (_, t) in c {
                if !t.is_empty() {
                    s.push_str("\n  acquisition: ");
                    s.push_str(t);
                }
            }
            s
        })
        .unwrap_or_default()
}

/// Snapshot of every thread currently holding a watched domain: hash, chain of domains held,
/// and the acquisition backtrace of the nested entry. A cycle shows as two or more entries
/// pointing at each other's domains.
pub fn all_chains_text() -> String {
    let hashes: Vec<u64> = {
        let chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
        chains.iter().map(|(h, _, _)| *h).collect()
    };
    let mut out = String::new();
    for hash in hashes {
        out.push_str(&format!("\n  {}\n", thread_wait_info(hash)));
        let chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, c)) = chains.iter().find(|(h, _, _)| *h == hash) {
            let names: Vec<&str> = c.iter().map(|(d, _)| d.name).collect();
            out.push_str(&format!("    chain: {}", names.join(" -> ")));
            for (_, t) in c {
                if !t.is_empty() {
                    out.push_str("\n    acquisition: ");
                    out.push_str(t);
                }
            }
        }
    }
    out
}

/// Warn + (once a minute) a full thread backtrace dump for a lock trip.
pub fn trip(watched: &WatchedLock, waited_ms: u128) {
    let held_ms = now_ns().saturating_sub(watched.held_since_ns.load(Ordering::Relaxed)) / 1_000_000;
    tracing::warn!(
        "lock watchdog: waited {waited_ms} ms for the {} (holder thread hash {:x}, held {held_ms} ms, \
         {} waiting, chain of holder: {}); waiter backtrace:\n{}all active holders:\n{}",
        watched.name,
        watched.holder.load(Ordering::Relaxed),
        watched.waiters.load(Ordering::Relaxed),
        chain_text(watched.holder.load(Ordering::Relaxed)),
        std::backtrace::Backtrace::force_capture(),
        all_chains_text(),
    );
    dump_threads(watched.name);
}

/// Attaches `gdb` as a child process and prints every thread's backtrace. The server sets
/// `PR_SET_PTRACER_ANY` at startup so this is allowed under yama `ptrace_scope = 1`. Throttled
/// to one dump per minute. The binary is `gdb` on PATH or `AAEMU_LOCK_WATCHDOG_GDB`.
pub fn dump_threads(context: &str) {
    const MIN_GAP_NS: u64 = 60_000_000_000;
    static LAST_DUMP_NS: AtomicU64 = AtomicU64::new(0);
    let now = now_ns();
    if now - LAST_DUMP_NS.load(Ordering::Relaxed) < MIN_GAP_NS {
        return;
    }
    LAST_DUMP_NS.store(now, Ordering::Relaxed);

    let gdb = std::env::var("AAEMU_LOCK_WATCHDOG_GDB").unwrap_or_else(|_| "gdb".to_string());
    let pid = std::process::id();
    // `timeout` guard: a gdb that prints the backtrace but hangs on detach would leave the
    // server group-stopped forever (observed once with a stuck gdb child).
    match std::process::Command::new("timeout")
        .args([
            "-k",
            "10",
            "120",
            &gdb,
            "-p",
            &pid.to_string(),
            "-batch",
            "-readnever",
            "-ex",
            "thread apply all bt",
        ])
        .output()
    {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            tracing::warn!("lock watchdog thread backtraces ({context}):\n{text}");
        }
        Err(e) => tracing::warn!("lock watchdog: gdb dump for {context} failed ({e})"),
    }
}

/// Allow a helper process to attach the server for backtraces.
pub fn enable_ptracer_any() {
    // PR_SET_PTRACER_ANY is 0xffffffffffffffff on 64-bit, not u32::MAX; the gdb child in
    // `dump_threads` needs this under yama ptrace_scope = 1.
    const PR_SET_PTRACER: i32 = 377;
    const PR_SET_PTRACER_ANY: u64 = 0xFFFF_FFFF_FFFF_FFFF;
    unsafe { libc::prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY as libc::c_ulong, 0, 0, 0) };
}

/// Watch the instrumented domains from a plain thread (never from a tokio worker: those threads
/// are the ones that can be parked in a lock).
pub fn start() {
    enable_ptracer_any();
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        for watched in [&OPERATION_SCOPE, &SPAWN_LOCK] {
            let holder = watched.holder.load(Ordering::Relaxed);
            if holder == 0 || watched.waiters.load(Ordering::Relaxed) == 0 {
                continue;
            }
            let held_ms = (now_ns().saturating_sub(watched.held_since_ns.load(Ordering::Relaxed))) / 1_000_000;
            if held_ms >= 5000 {
                tracing::warn!(
                    "lock watchdog: {} held {held_ms} ms by thread hash {holder:x}, {} waiting, chain: {}",
                    watched.name,
                    watched.waiters.load(Ordering::Relaxed),
                    chain_text(holder)
                );
                dump_threads(watched.name);
            }
        }
    });
}

pub fn thread_hash(id: std::thread::ThreadId) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&format!("{id:?}"), &mut h);
    std::hash::Hasher::finish(&h)
}

pub fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reentrant_state_allows_same_thread_reentry() {
        // Own watchdog domain: the global TEAM_LOCK is shared with parallel
        // deadlock tests, which can clear the holder between acquire and assert.
        let domain: &'static WatchedLock = Box::leak(Box::new(WatchedLock::new("reentry test lock")));
        let state: ReentrantState<u32> = ReentrantState::new(domain);
        let outer = state.lock();
        let inner = state.lock(); // same thread: must not park
        assert_eq!(*inner, 0);
        drop(inner);
        assert_ne!(domain.holder.load(Ordering::Relaxed), 0); // outer still held
        drop(outer);
        assert_eq!(domain.holder.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn watched_lock_tracks_holder_waiters_and_trip() {
        let w = WatchedLock::new("test lock");
        let h = thread_hash(std::thread::current().id());
        assert_eq!(w.holder.load(Ordering::Relaxed), 0);
        w.note_acquired(h);
        assert_eq!(w.holder.load(Ordering::Relaxed), h);
        w.note_wait();
        assert_eq!(w.waiters.load(Ordering::Relaxed), 1);
        // A hold of 6 s with a waiter is what the watchdog flags.
        w.held_since_ns.store(now_ns() - 6_000_000_000, Ordering::Relaxed);
        let held_ms = (now_ns() - w.held_since_ns.load(Ordering::Relaxed)) / 1_000_000;
        assert!(held_ms >= 5000);
        w.note_wait_end();
        w.note_released();
        assert_eq!(w.holder.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn missing_gdb_does_not_panic_the_trip() {
        // Resolution must not panic when the binary is absent; the trip path just warns.
        std::env::set_var("AAEMU_LOCK_WATCHDOG_GDB", "/definitely/not/here/gdb");
        let w = WatchedLock::new("test lock");
        trip(&w, 2000); // must return normally
        std::env::remove_var("AAEMU_LOCK_WATCHDOG_GDB");
    }

    #[test]
    fn chain_records_nested_domains() {
        let hash = thread_hash(std::thread::current().id());
        note_enter(hash, &SPAWN_LOCK);
        note_enter(hash, &OPERATION_SCOPE);
        assert!(chain_text(hash).starts_with("npc spawn lock -> economy operation scope"));
        assert!(chain_text(hash).contains("acquisition:"));
        // Leaving the inner domain leaves the outer one.
        note_leave(hash, &OPERATION_SCOPE);
        assert_eq!(chain_text(hash), "npc spawn lock");
        note_leave(hash, &SPAWN_LOCK);
        assert_eq!(chain_text(hash), "");
    }
}
