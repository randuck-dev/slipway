//! Running processes (spec P-2, P-4, P-5): timeouts, a cap on concurrent
//! processes, GIT_OPTIONAL_LOCKS=0 for git, per-command stats.
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// At most this many processes at once (P-2).
pub const MAX_CONCURRENT: usize = 4;
/// Default timeout of a call (P-2).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
/// Timeout of a `gh` call (P-2).
pub const GH_TIMEOUT: Duration = Duration::from_secs(30);

/// What a call may set. `high` lets session-state calls jump the queue (P-2).
#[derive(Debug, Clone, Default)]
pub struct RunOpts {
    pub cwd: Option<PathBuf>,
    /// None: 10 s, or 30 s for `gh`.
    pub timeout: Option<Duration>,
    pub high: bool,
    pub stdin: Option<String>,
    pub env: Vec<(String, String)>,
}

/// A finished process. A non-zero exit is not an error here; callers decide.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// -1 when the process was ended by a signal.
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunError {
    /// The executable isn't installed (P-5): callers turn the feature off.
    NotFound(String),
    /// Killed after the timeout.
    Timeout {
        cmd: String,
        after: Duration,
    },
    Io(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::NotFound(c) => write!(f, "{c} is not installed"),
            RunError::Timeout { cmd, after } => {
                write!(f, "{cmd} timed out after {} s", after.as_secs())
            }
            RunError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Per-command numbers for `slipway stats` (P-4).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CmdStat {
    pub name: String,
    pub count: u64,
    pub total_ms: u64,
    pub timeouts: u64,
    /// Could not start, timed out, or exited non-zero.
    pub failures: u64,
}

#[derive(Default)]
struct Gate {
    running: usize,
    high_waiting: usize,
}

struct Inner {
    max: usize,
    gate: Mutex<Gate>,
    cv: Condvar,
    stats: Mutex<HashMap<String, CmdStat>>,
}

/// Runs processes under the cap, with timeouts and stats. Cheap to clone.
#[derive(Clone)]
pub struct Runner {
    inner: Arc<Inner>,
}

impl Default for Runner {
    fn default() -> Self {
        Self::with_limit(MAX_CONCURRENT)
    }
}

/// Takes a lock even if another thread panicked while holding it.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Frees a slot when dropped.
struct Slot<'a>(&'a Inner);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        lock(&self.0.gate).running -= 1;
        self.0.cv.notify_all();
    }
}

fn base_name(arg0: &str) -> &str {
    arg0.rsplit('/').next().unwrap_or(arg0)
}

impl Runner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_limit(max: usize) -> Self {
        Runner {
            inner: Arc::new(Inner {
                max: max.max(1),
                gate: Mutex::new(Gate::default()),
                cv: Condvar::new(),
                stats: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Waits for a free slot; high-priority callers go before normal ones.
    fn acquire(&self, high: bool) -> Slot<'_> {
        let inner = &*self.inner;
        let mut g = lock(&inner.gate);
        if high {
            g.high_waiting += 1;
        }
        while g.running >= inner.max || (!high && g.high_waiting > 0) {
            g = inner.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        if high {
            g.high_waiting -= 1;
        }
        g.running += 1;
        Slot(inner)
    }

    /// Runs `argv` (P-2). Waiting for a slot does not count against the timeout.
    pub fn run(&self, argv: &[&str], opts: RunOpts) -> Result<Output, RunError> {
        let Some(first) = argv.first() else {
            return Err(RunError::Io("empty command".into()));
        };
        let name = base_name(first).to_string();
        let started;
        let result = {
            let _slot = self.acquire(opts.high);
            started = Instant::now();
            execute(&name, argv, &opts)
        };
        self.record(&name, started.elapsed(), &result);
        result
    }

    fn record(&self, name: &str, took: Duration, result: &Result<Output, RunError>) {
        let mut stats = lock(&self.inner.stats);
        let s = stats.entry(name.to_string()).or_insert_with(|| CmdStat {
            name: name.to_string(),
            ..CmdStat::default()
        });
        s.count += 1;
        s.total_ms += took.as_millis() as u64;
        match result {
            Ok(o) if o.ok() => {}
            Ok(_) => s.failures += 1,
            Err(RunError::Timeout { .. }) => {
                s.failures += 1;
                s.timeouts += 1;
            }
            Err(_) => s.failures += 1,
        }
    }

    /// Stats per command name (P-4), sorted by total time, largest first.
    pub fn stats(&self) -> Vec<CmdStat> {
        let mut v: Vec<CmdStat> = lock(&self.inner.stats).values().cloned().collect();
        v.sort_by(|a, b| b.total_ms.cmp(&a.total_ms).then(a.name.cmp(&b.name)));
        v
    }
}

fn read_all<R: Read + Send + 'static>(mut r: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        buf
    })
}

fn spawn(name: &str, argv: &[&str], opts: &RunOpts) -> Result<std::process::Child, RunError> {
    if let Some(cwd) = &opts.cwd
        && !cwd.is_dir()
    {
        return Err(RunError::Io(format!(
            "{name}: directory {} does not exist",
            cwd.display()
        )));
    }
    let mut cmd = Command::new(argv[0]);
    cmd.args(&argv[1..])
        .stdin(if opts.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    if let Some(cwd) = &opts.cwd {
        cmd.current_dir(cwd);
    }
    if name == "git" {
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
    }
    cmd.envs(opts.env.iter().map(|(k, v)| (k, v)));
    cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => RunError::NotFound(name.to_string()),
        _ => RunError::Io(format!("{name}: {e}")),
    })
}

fn join_reader(h: Option<thread::JoinHandle<Vec<u8>>>, timeout: Duration) -> Option<Vec<u8>> {
    let h = h?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(h.join().ok());
    });
    rx.recv_timeout(timeout).ok().flatten()
}

fn execute(name: &str, argv: &[&str], opts: &RunOpts) -> Result<Output, RunError> {
    let timeout = opts.timeout.unwrap_or(if name == "gh" {
        GH_TIMEOUT
    } else {
        DEFAULT_TIMEOUT
    });
    let mut child = spawn(name, argv, opts)?;
    if let (Some(text), Some(mut stdin)) = (opts.stdin.clone(), child.stdin.take()) {
        thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let out = child.stdout.take().map(read_all);
    let err = child.stderr.take().map(read_all);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= deadline => {
                if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                let wait = Duration::from_millis(500);
                let _ = join_reader(out, wait);
                let _ = join_reader(err, wait);
                return Err(RunError::Timeout {
                    cmd: name.to_string(),
                    after: timeout,
                });
            }
            Ok(None) => thread::sleep(Duration::from_millis(2)),
            Err(e) => return Err(RunError::Io(format!("{name}: {e}"))),
        }
    };
    let text = |h: Option<thread::JoinHandle<Vec<u8>>>| {
        h.and_then(|h| h.join().ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    };
    Ok(Output {
        code: status.code().unwrap_or(-1),
        stdout: text(out),
        stderr: text(err),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sh(r: &Runner, script: &str, opts: RunOpts) -> Result<Output, RunError> {
        r.run(&["sh", "-c", script], opts)
    }

    #[test]
    fn captures_output_and_exit_code() {
        let r = Runner::new();
        let o = sh(&r, "echo hi; echo oops >&2; exit 3", RunOpts::default()).unwrap();
        assert_eq!(o.code, 3);
        assert_eq!(o.stdout, "hi\n");
        assert_eq!(o.stderr, "oops\n");
    }

    #[test]
    fn feeds_stdin_env_and_cwd() {
        let r = Runner::new();
        let dir = tempfile::tempdir().unwrap();
        let opts = RunOpts {
            cwd: Some(dir.path().to_path_buf()),
            stdin: Some("from stdin".into()),
            env: vec![("SLIPWAY_X".into(), "7".into())],
            ..RunOpts::default()
        };
        let o = sh(&r, "cat; echo; echo $SLIPWAY_X; pwd", opts).unwrap();
        assert!(o.stdout.starts_with("from stdin\n7\n"), "{}", o.stdout);
        assert!(
            o.stdout
                .trim_end()
                .ends_with(dir.path().file_name().unwrap().to_str().unwrap())
        );
    }

    #[test]
    fn missing_executable_is_its_own_error() {
        let r = Runner::new();
        let e = r
            .run(&["slipway-no-such-tool"], RunOpts::default())
            .unwrap_err();
        assert_eq!(e, RunError::NotFound("slipway-no-such-tool".into()));
    }

    #[test]
    fn missing_cwd_is_not_reported_as_missing_tool() {
        let r = Runner::new();
        let opts = RunOpts {
            cwd: Some("/slipway/does/not/exist".into()),
            ..RunOpts::default()
        };
        assert!(matches!(sh(&r, "true", opts), Err(RunError::Io(_))));
    }

    #[test]
    fn timeout_kills_the_child() {
        let r = Runner::new();
        let opts = RunOpts {
            timeout: Some(Duration::from_millis(100)),
            ..RunOpts::default()
        };
        let t = Instant::now();
        let e = sh(&r, "sleep 5", opts).unwrap_err();
        assert!(matches!(e, RunError::Timeout { .. }));
        assert!(t.elapsed() < Duration::from_secs(3));
        let s = &r.stats()[0];
        assert_eq!(
            (s.name.as_str(), s.count, s.timeouts, s.failures),
            ("sh", 1, 1, 1)
        );
    }

    #[test]
    fn timeout_kills_the_whole_process_group() {
        let r = Runner::new();
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let script = format!("sleep 30 & echo $! > {}; wait", pidfile.display());
        let opts = RunOpts {
            timeout: Some(Duration::from_millis(150)),
            ..RunOpts::default()
        };
        assert!(matches!(
            sh(&r, &script, opts),
            Err(RunError::Timeout { .. })
        ));
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut dead = false;
        for _ in 0..50 {
            if rustix::process::Pid::from_raw(pid)
                .is_none_or(|p| rustix::process::test_kill_process(p).is_err())
            {
                dead = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(dead, "grandchild {pid} survived the timeout");
    }

    #[test]
    fn git_runs_without_optional_locks() {
        let r = Runner::new();
        // A script named git sees what the child environment holds.
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("git");
        std::fs::write(&script, "#!/bin/sh\necho $GIT_OPTIONAL_LOCKS\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let o = r
            .run(&[script.to_str().unwrap()], RunOpts::default())
            .unwrap();
        assert_eq!(o.stdout, "0\n");
    }

    #[test]
    fn stats_count_calls_time_and_failures() {
        let r = Runner::new();
        sh(&r, "true", RunOpts::default()).unwrap();
        sh(&r, "exit 1", RunOpts::default()).unwrap();
        let _ = r.run(&["slipway-no-such-tool"], RunOpts::default());
        let stats = r.stats();
        let s = stats.iter().find(|s| s.name == "sh").unwrap();
        assert_eq!((s.count, s.failures, s.timeouts), (2, 1, 0));
        let m = stats
            .iter()
            .find(|s| s.name == "slipway-no-such-tool")
            .unwrap();
        assert_eq!((m.count, m.failures), (1, 1));
    }

    #[test]
    fn never_more_than_the_limit_at_once() {
        let r = Runner::with_limit(2);
        let now = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let hs: Vec<_> = (0..6)
            .map(|_| {
                let (r, now, peak) = (r.clone(), now.clone(), peak.clone());
                thread::spawn(move || {
                    let slot = r.acquire(false);
                    let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(n, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(30));
                    now.fetch_sub(1, Ordering::SeqCst);
                    drop(slot);
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(peak.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn high_priority_jumps_the_queue() {
        let r = Runner::with_limit(1);
        let order = Arc::new(Mutex::new(Vec::new()));
        let first = r.acquire(false);
        let spawn_waiter = |high: bool, tag: &'static str| {
            let (r, order) = (r.clone(), order.clone());
            thread::spawn(move || {
                let _s = r.acquire(high);
                lock(&order).push(tag);
            })
        };
        let low = spawn_waiter(false, "low");
        thread::sleep(Duration::from_millis(50));
        let high = spawn_waiter(true, "high");
        thread::sleep(Duration::from_millis(50));
        drop(first);
        low.join().unwrap();
        high.join().unwrap();
        assert_eq!(*lock(&order), vec!["high", "low"]);
    }
}
