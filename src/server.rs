//! `slipway serve`, `stop`, `status`, `stats`, `connect` (spec A-1 … A-6): the server owns
//! every poll and action; clients talk JSON lines over a Unix socket (A-2).
use crate::collect::{self, Collector, Ctx, Due, canon, is_within, lock};
use crate::git;
use crate::harness;
use crate::model::{self, Call, Event, Request, Response, Snapshot, State};
use crate::notes::{self, Note};
use crate::paths;
use crate::proc::RunOpts;
use crate::store;
use crate::stream::{self, Streams};
use crate::tmux;
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

/// tmux, ps, worktrees and changes are polled this often (P-1).
const LIVE_EVERY: Duration = Duration::from_secs(5);
/// PRs are polled this often (P-1).
const PRS_EVERY: Duration = Duration::from_secs(30);

/// Everything the server needs to know about its surroundings, so tests
/// don't need environment variables.
#[derive(Debug, Clone)]
pub struct Config {
    pub socket: PathBuf,
    pub state_dir: PathBuf,
    pub data_dir: PathBuf,
    pub home: PathBuf,
    /// `tmux -L <name>`: a separate tmux server (tests, SLIPWAY_TMUX_SOCKET).
    pub tmux_socket: Option<String>,
}

impl Config {
    pub fn from_env() -> Config {
        Config {
            socket: paths::socket(),
            state_dir: paths::state_dir(),
            data_dir: paths::data_dir(),
            home: paths::home(),
            tmux_socket: std::env::var("SLIPWAY_TMUX_SOCKET")
                .ok()
                .filter(|s| !s.is_empty()),
        }
    }
}

#[derive(Debug)]
pub enum ServeError {
    /// A live server already answers on the socket (A-1).
    Running(PathBuf),
    Other(String),
}

#[derive(Default)]
struct Ctl {
    refresh_req: u64,
    refresh_done: u64,
    rebuild_req: u64,
    rebuild_done: u64,
    hints: std::collections::BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Look at everything now (P-3).
    Refresh,
    /// Rebuild the snapshot from what is known (a store or notes change).
    Rebuild,
}

struct Sub {
    tx: mpsc::Sender<Event>,
    alive: Arc<AtomicBool>,
}

struct Shared {
    ctx: Arc<Ctx>,
    collector: Mutex<Collector>,
    snapshot: RwLock<Arc<Snapshot>>,
    subs: Mutex<Vec<Sub>>,
    ctl: Mutex<Ctl>,
    cv: Condvar,
    shutdown: AtomicBool,
    started: Instant,
    prs_running: AtomicBool,
    history_running: AtomicBool,
    streams: Streams,
    notes_lock: Mutex<()>,
}

/// One client connection: where responses and events are written.
struct Conn {
    out: Arc<Mutex<UnixStream>>,
    alive: Arc<AtomicBool>,
    /// Pane output events (ST-1): made by the first `watch`.
    pane_events: Mutex<PaneEvents>,
}

#[derive(Default)]
struct PaneEvents {
    tx: Option<stream::Subscriber>,
    /// Not drained yet: events wait until the `watch` response is written.
    pending: Option<stream::EventReceiver>,
}

impl Conn {
    /// Identifies the connection in the stream registry.
    fn id(&self) -> usize {
        Arc::as_ptr(&self.alive) as usize
    }

    /// The channel `watch` sends output events into (ST-1).
    fn pane_sender(&self) -> stream::Subscriber {
        let mut g = lock(&self.pane_events);
        if let Some(tx) = &g.tx {
            return tx.clone();
        }
        let (tx, rx) = stream::Subscriber::new();
        g.tx = Some(tx.clone());
        g.pending = Some(rx);
        tx
    }

    /// Starts writing queued pane events; called after a response went out,
    /// so a pane's first output never overtakes its `watch` answer.
    fn flush_pane_events(&self) {
        let Some(rx) = lock(&self.pane_events).pending.take() else {
            return;
        };
        let out = Arc::clone(&self.out);
        let alive = Arc::clone(&self.alive);
        std::thread::spawn(move || {
            while let Some(ev) = rx.recv() {
                if write_json(&out, &ev).is_err() {
                    alive.store(false, Ordering::Relaxed);
                    break;
                }
            }
        });
    }
}

// ---- starting and stopping -----------------------------------------------

/// `slipway serve` (spec A-1, A-2, A-5).
pub fn cmd_serve() -> i32 {
    match serve(Config::from_env()) {
        Ok(()) => 0,
        Err(ServeError::Running(sock)) => {
            eprintln!("slipway: a server already runs on {}", sock.display());
            1
        }
        Err(ServeError::Other(e)) => {
            eprintln!("slipway: {e}");
            1
        }
    }
}

/// Binds the socket: a stale file is removed, a live server is an error (A-1).
fn bind(path: &Path) -> Result<UnixListener, ServeError> {
    let other = |e: std::io::Error| ServeError::Other(format!("{}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(other)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(ServeError::Running(path.to_path_buf()));
        }
        std::fs::remove_file(path).map_err(other)?;
    }
    match UnixListener::bind(path) {
        Ok(l) => {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
            Ok(l)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            Err(ServeError::Running(path.to_path_buf()))
        }
        Err(e) => Err(other(e)),
    }
}

/// Runs the server until a client sends `stop` (A-6). Returns when it is
/// stopped; the socket file is removed.
pub fn serve(cfg: Config) -> Result<(), ServeError> {
    let listener = bind(&cfg.socket)?;
    let socket = cfg.socket.clone();
    let shared = Arc::new(Shared::new(cfg));
    shared.first_poll();
    let poller = Arc::clone(&shared);
    std::thread::spawn(move || poller.poll_loop());
    for stream in listener.incoming() {
        if shared.shutdown.load(Ordering::Relaxed) {
            break;
        }
        let Ok(stream) = stream else { continue };
        let sh = Arc::clone(&shared);
        std::thread::spawn(move || handle_conn(sh, stream));
    }
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

impl Shared {
    fn new(cfg: Config) -> Shared {
        let ctx = Arc::new(Ctx::new(cfg));
        let streams = Streams::new(ctx.tmux.clone());
        Shared {
            collector: Mutex::new(Collector::new(Arc::clone(&ctx))),
            ctx,
            snapshot: RwLock::new(Arc::new(Snapshot::default())),
            subs: Mutex::new(Vec::new()),
            ctl: Mutex::new(Ctl::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            started: Instant::now(),
            prs_running: AtomicBool::new(false),
            history_running: AtomicBool::new(false),
            streams,
            notes_lock: Mutex::new(()),
        }
    }

    fn current(&self) -> Arc<Snapshot> {
        match self.snapshot.read() {
            Ok(g) => Arc::clone(&g),
            Err(e) => Arc::clone(&e.into_inner()),
        }
    }

    fn subscribed(&self) -> bool {
        lock(&self.subs)
            .iter()
            .any(|s| s.alive.load(Ordering::Relaxed))
    }

    /// Makes the first snapshot before any client asks (facts, worktrees).
    fn first_poll(&self) {
        let due = Due {
            live: true,
            force: true,
            subscribed: false,
            rebuild: true,
        };
        let mut c = lock(&self.collector);
        c.poll_light(&due);
        self.store_snapshot(&c);
    }

    fn store_snapshot(&self, c: &Collector) {
        let snap = Arc::new(c.snapshot().clone());
        match self.snapshot.write() {
            Ok(mut g) => *g = snap,
            Err(e) => *e.into_inner() = snap,
        }
    }

    /// Stores the collector's snapshot and tells subscribers what changed.
    fn publish(&self, c: &Collector, what: &[String]) {
        self.store_snapshot(c);
        let mut what: Vec<String> = what.to_vec();
        what.sort();
        what.dedup();
        if what.is_empty() {
            return;
        }
        let ev = Event {
            event: "changed".into(),
            what,
            pane: None,
            data: None,
        };
        lock(&self.subs)
            .retain(|s| s.alive.load(Ordering::Relaxed) && s.tx.send(ev.clone()).is_ok());
    }

    /// Asks the poller for work; with `wait` returns once it is done (P-3).
    fn request(&self, kind: Kind, hint: Option<&str>, wait: bool) {
        let mut g = lock(&self.ctl);
        let target = match kind {
            Kind::Refresh => {
                g.refresh_req += 1;
                g.refresh_req
            }
            Kind::Rebuild => {
                g.rebuild_req += 1;
                g.rebuild_req
            }
        };
        if let Some(h) = hint {
            g.hints.insert(h.to_string());
        }
        self.cv.notify_all();
        let deadline = Instant::now() + Duration::from_secs(60);
        while wait && !self.shutdown.load(Ordering::Relaxed) && Instant::now() < deadline {
            let done = if kind == Kind::Refresh {
                g.refresh_done
            } else {
                g.rebuild_done
            };
            if done >= target {
                break;
            }
            g = self
                .cv
                .wait_timeout(g, Duration::from_millis(200))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Waits up to a second for a request, then takes what is pending.
    fn wait_for_work(&self) -> (u64, u64, Vec<String>) {
        let mut g = lock(&self.ctl);
        let pending = |g: &Ctl| g.refresh_req > g.refresh_done || g.rebuild_req > g.rebuild_done;
        if !pending(&g) && !self.shutdown.load(Ordering::Relaxed) {
            g = self
                .cv
                .wait_timeout(g, Duration::from_secs(1))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let hints = std::mem::take(&mut g.hints).into_iter().collect();
        (g.refresh_req, g.rebuild_req, hints)
    }

    fn mark_done(&self, refresh: u64, rebuild: u64) {
        let mut g = lock(&self.ctl);
        g.refresh_done = g.refresh_done.max(refresh);
        g.rebuild_done = g.rebuild_done.max(rebuild);
        self.cv.notify_all();
    }

    // -- polling (P-1 … P-3, A-5)

    fn poll_loop(self: Arc<Self>) {
        let (mut last_live, mut last_prs, mut last_hist): (
            Option<Instant>,
            Option<Instant>,
            Option<Instant>,
        ) = (None, None, None);
        while !self.shutdown.load(Ordering::Relaxed) {
            let (refresh_t, rebuild_t, hints) = self.wait_for_work();
            if self.shutdown.load(Ordering::Relaxed) {
                break;
            }
            let (refresh_done, rebuild_done) = {
                let g = lock(&self.ctl);
                (g.refresh_done, g.rebuild_done)
            };
            let subscribed = self.subscribed();
            let force = refresh_t > refresh_done;
            let live = force || (subscribed && due_since(last_live, LIVE_EVERY));
            let due = Due {
                live,
                force,
                subscribed,
                rebuild: force || rebuild_t > rebuild_done || !hints.is_empty(),
            };
            let mut what = hints;
            let polled = lock(&self.collector).poll_light(&due);
            if live {
                last_live = Some(Instant::now());
            }
            if let Some(ev) = polled {
                what.extend(ev);
                self.publish(&lock(&self.collector), &what);
            }
            self.slow_stages(
                force,
                subscribed,
                (&mut last_prs, &mut last_hist),
                due.rebuild,
            );
            self.mark_done(refresh_t, rebuild_t);
        }
    }

    /// PRs and history: inline for a refresh, else in their own threads so
    /// the facts keep flowing while `gh` is slow (A-5).
    fn slow_stages(
        self: &Arc<Self>,
        force: bool,
        subscribed: bool,
        last: (&mut Option<Instant>, &mut Option<Instant>),
        rebuilt: bool,
    ) {
        let (last_prs, last_hist) = last;
        let interval = lock(&self.collector).history_interval();
        let missing = rebuilt && lock(&self.collector).history_missing();
        if force || missing {
            if force {
                self.slow_prs();
                *last_prs = Some(Instant::now());
            }
            if interval.is_some() {
                self.slow_history();
                *last_hist = Some(Instant::now());
            }
            return;
        }
        if !subscribed {
            return;
        }
        if due_since(*last_prs, PRS_EVERY) {
            *last_prs = Some(Instant::now());
            self.spawn_once(|s| &s.prs_running, Self::slow_prs);
        }
        if let Some(every) = interval
            && due_since(*last_hist, every)
        {
            *last_hist = Some(Instant::now());
            self.spawn_once(|s| &s.history_running, Self::slow_history);
        }
    }

    fn spawn_once(self: &Arc<Self>, flag: fn(&Shared) -> &AtomicBool, job: fn(&Shared) -> bool) {
        if flag(self).swap(true, Ordering::SeqCst) {
            return;
        }
        let sh = Arc::clone(self);
        std::thread::spawn(move || {
            job(&sh);
            flag(&sh).store(false, Ordering::SeqCst);
        });
    }

    /// One `gh pr list` per GitHub repo; the lock is not held while waiting (PR-3, PR-5).
    fn slow_prs(&self) -> bool {
        let repos = lock(&self.collector).prs_plan();
        if repos.is_empty() {
            return false;
        }
        let fetched = collect::prs_fetch(&self.ctx, &repos);
        let mut c = lock(&self.collector);
        let changed = c.prs_apply(fetched);
        if changed {
            let mut what = vec!["prs".to_string()];
            what.extend(c.rebuild());
            self.publish(&c, &what);
        }
        changed
    }

    fn slow_history(&self) -> bool {
        let h = collect::history_fetch(&self.ctx);
        let mut c = lock(&self.collector);
        let changed = c.history_apply(h);
        if changed {
            let mut what = vec!["history".to_string()];
            what.extend(c.rebuild());
            self.publish(&c, &what);
        }
        changed
    }
}

fn due_since(last: Option<Instant>, every: Duration) -> bool {
    last.is_none_or(|t| t.elapsed() >= every)
}

// ---- connections -----------------------------------------------------------

fn write_json<T: Serialize>(out: &Mutex<UnixStream>, v: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_string(v).map_err(std::io::Error::other)?;
    line.push('\n');
    lock(out).write_all(line.as_bytes())
}

fn handle_conn(sh: Arc<Shared>, stream: UnixStream) {
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let conn = Conn {
        out: Arc::new(Mutex::new(writer)),
        alive: Arc::new(AtomicBool::new(true)),
        pane_events: Mutex::new(PaneEvents::default()),
    };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let (resp, stop) = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                let stop = req.call == Call::Stop;
                (answer(&sh, &conn, req), stop)
            }
            Err(e) => (fail(0, format!("bad request: {e}")), false),
        };
        if write_json(&conn.out, &resp).is_err() {
            break;
        }
        conn.flush_pane_events();
        if stop {
            sh.stop();
            break;
        }
    }
    conn.alive.store(false, Ordering::Relaxed);
    sh.streams.drop_conn(conn.id());
}

fn fail(id: u64, error: String) -> Response {
    Response {
        id,
        ok: false,
        result: None,
        error: Some(error),
    }
}

fn answer(sh: &Arc<Shared>, conn: &Conn, req: Request) -> Response {
    match sh.dispatch(conn, req.call) {
        Ok(v) => Response {
            id: req.id,
            ok: true,
            result: Some(v),
            error: None,
        },
        Err(e) => fail(req.id, e),
    }
}

impl Shared {
    /// Ends the accept loop (A-6): the loop checks the flag after each connection.
    fn stop(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.cv.notify_all();
        let _ = UnixStream::connect(&self.ctx.cfg.socket);
    }

    fn subscribe(&self, conn: &Conn) {
        let (tx, rx) = mpsc::channel::<Event>();
        let alive = Arc::clone(&conn.alive);
        lock(&self.subs).push(Sub {
            tx,
            alive: Arc::clone(&alive),
        });
        let out = Arc::clone(&conn.out);
        std::thread::spawn(move || {
            for ev in rx {
                if write_json(&out, &ev).is_err() {
                    alive.store(false, Ordering::Relaxed);
                    break;
                }
            }
        });
        // Look at everything now, so the client's first snapshot is fresh.
        self.request(Kind::Refresh, None, false);
    }

    fn dispatch(self: &Arc<Self>, conn: &Conn, call: Call) -> Result<Value, String> {
        match call {
            Call::Watch { pane } => {
                let screen = self.streams.watch(conn.id(), &conn.pane_sender(), &pane)?;
                serde_json::to_value(screen).map_err(|e| e.to_string())
            }
            Call::Unwatch { pane } => {
                self.streams.unwatch(conn.id(), &pane);
                Ok(json!({}))
            }
            Call::Keys { pane, data } => self.streams.keys(&pane, &data).map(|()| json!({})),
            Call::Resize { pane, cols, rows } => {
                self.streams.resize(&pane, cols, rows).map(|()| json!({}))
            }
            Call::OpenFile {
                worktree,
                file,
                line,
                client,
            } => self.open_file(
                &worktree,
                &file,
                line,
                client.as_deref(),
                std::env::var("EDITOR").ok().as_deref(),
            ),
            Call::Scroll { pane, lines } => self.streams.scroll(&pane, lines).map(|()| json!({})),
            Call::Snapshot => serde_json::to_value(&*self.current()).map_err(|e| e.to_string()),
            Call::Subscribe => {
                self.subscribe(conn);
                Ok(json!({}))
            }
            Call::Refresh => {
                self.request(Kind::Refresh, None, true);
                Ok(json!({}))
            }
            Call::Fold { key, folded } => self.fold(&key, folded),
            Call::Jump { session, client } => self.jump(&session, client.as_deref()),
            Call::JumpPane { pane, client } => self.jump_pane(&pane, client.as_deref()),
            Call::Resume {
                harness,
                id,
                cwd,
                client,
            } => self.resume(&harness, &id, &cwd, client.as_deref()),
            Call::Start {
                worktree,
                harness,
                new_conversation,
                client,
            } => self.start(
                &worktree,
                harness.as_deref(),
                new_conversation,
                client.as_deref(),
            ),
            Call::NewWorktree {
                repo,
                branch,
                harness,
                client,
            } => self.new_worktree(&repo, &branch, harness.as_deref(), client.as_deref()),
            Call::Review { worktree, owner } => self.review(&worktree, owner.as_deref()),
            Call::SideBySide { worktree, client } => {
                self.side_by_side(&worktree, client.as_deref())
            }
            Call::AddNote {
                owner,
                worktree,
                file,
                start,
                end,
                text,
            } => self.add_note(
                &owner,
                Note {
                    worktree,
                    file,
                    start,
                    end,
                    text,
                },
            ),
            Call::Notes { owner } => to_json(&notes::load(&owner)),
            Call::NotesMessage { owner, worktree } => {
                let all = notes::load(&owner);
                Ok(json!(notes::message(&all, worktree.as_deref())))
            }
            Call::SendNotes { session, force } => self.send_notes(&session, force),
            Call::CleanupPlan {
                session,
                worktree,
                repo,
            } => self.cleanup_plan(session.as_deref(), worktree.as_deref(), repo.as_deref()),
            Call::CleanupRun {
                session,
                worktrees,
                close_session,
            } => self.cleanup_run(session.as_deref(), &worktrees, close_session),
            Call::SectionNew { name } => self.edit_sections(|s| s.add(&name)),
            Call::SectionRename { from, to } => self.edit_sections(|s| s.rename(&from, &to)),
            Call::SectionDelete { name } => self.edit_sections(|s| {
                s.remove(&name);
                Ok(())
            }),
            Call::SectionMove { session, section } => {
                self.edit_sections(|s| s.assign(&session, section.as_deref()))
            }
            Call::Stats => Ok(self.stats()),
            Call::Stop => Ok(json!({})),
        }
    }
}

fn to_json<T: Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---- sections and folds (SEC-*, ALL-2) -----------------------------------------

impl Shared {
    /// Changes the sections, saves them and waits for the new snapshot.
    fn edit_sections(
        &self,
        f: impl FnOnce(&mut store::Sections) -> Result<(), store::StoreError>,
    ) -> Result<Value, String> {
        {
            let mut s = lock(&self.ctx.sections);
            f(&mut s).map_err(err)?;
            store::save_sections_to(&self.ctx.cfg.data_dir, &s).map_err(err)?;
        }
        self.request(Kind::Rebuild, Some("sections"), true);
        Ok(json!({}))
    }

    /// The All sessions tree and sessions' worktrees start collapsed, so their
    /// keys store "open" (ALL-2, T-9); the others store "folded".
    fn fold(&self, key: &str, folded: bool) -> Result<Value, String> {
        self.edit_sections(|s| {
            if key == "all" || key.starts_with("all:") || key.starts_with("session:") {
                s.set_folded(&format!("open:{key}"), !folded);
            } else {
                s.set_folded(key, folded);
            }
            Ok(())
        })
    }
}

// ---- tmux helpers ----------------------------------------------------------------

/// Keeps a window open as a shell after the harness exits (ST-3).
fn keep_open(argv: Vec<String>) -> Vec<String> {
    let mut v: Vec<String> = ["sh", "-c", "\"$@\"; exec \"${SHELL:-/bin/sh}\"", "sh"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(argv);
    v
}

/// R-1 `e`: `file` as a path relative to the worktree, refusing absolute
/// paths and anything that leaves the worktree (`..`, or a symlink out).
fn file_in_worktree(worktree: &Path, file: &str) -> Result<String, String> {
    use std::path::Component;
    let rel = Path::new(file);
    let plain = !file.is_empty()
        && !file.contains('\0')
        && rel
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !plain {
        return Err(format!("\"{file}\" is not a path inside the worktree"));
    }
    let root = worktree.canonicalize().map_err(err)?;
    let mut cur = worktree.to_path_buf();
    for component in rel.components() {
        cur.push(component);
        match std::fs::symlink_metadata(&cur) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(err(e)),
            Ok(_) => {
                let real = cur
                    .canonicalize()
                    .map_err(|_| format!("\"{file}\" leaves the worktree"))?;
                if !real.starts_with(&root) {
                    return Err(format!("\"{file}\" leaves the worktree"));
                }
            }
        }
    }
    Ok(file.to_string())
}

/// The editor command for `file` at `line` (R-1 `e`): `$EDITOR` (may carry
/// arguments), else nvim when it is on PATH, else vi; `+<line> <file>`.
fn editor_argv(editor: Option<&str>, line: u32, file: &str) -> Vec<String> {
    let mut argv: Vec<String> = editor
        .map(|e| e.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    if argv.is_empty() {
        let nvim = on_path("nvim");
        argv.push(if nvim { "nvim" } else { "vi" }.to_string());
    }
    argv.push(format!("+{}", line.max(1)));
    argv.push(file.to_string());
    argv
}

fn on_path(exe: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()))
}

fn hex6() -> String {
    format!("{:06x}", fastrand::u32(..0x100_0000))
}

impl Shared {
    fn tmux_out(&self, args: &[&str]) -> Result<String, String> {
        let mut argv = vec!["tmux"];
        if let Some(s) = &self.ctx.cfg.tmux_socket {
            argv.extend(["-L", s]);
        }
        argv.extend(args);
        let o = self
            .ctx
            .runner
            .run(&argv, RunOpts::default())
            .map_err(err)?;
        if o.ok() {
            Ok(o.stdout)
        } else {
            Err(format!("tmux: {}", o.stderr.trim()))
        }
    }

    /// The tmux session new windows go into: the client's, else the first.
    fn tmux_session(&self, client: Option<&str>) -> Result<String, String> {
        let out = match client {
            Some(c) => self.tmux_out(&["display-message", "-p", "-c", c, "#{session_id}"])?,
            None => self.tmux_out(&["list-sessions", "-F", "#{session_id}"])?,
        };
        out.lines()
            .next()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .ok_or_else(|| "no tmux session to open a window in".to_string())
    }

    /// A new window, optionally switching the client to it (J-2 … J-5).
    fn open(
        &self,
        client: Option<&str>,
        cwd: &Path,
        argv: Vec<String>,
        name: &str,
        jump: bool,
    ) -> Result<tmux::NewWindow, String> {
        let session = self.tmux_session(client)?;
        let cwd = if cwd.is_dir() {
            cwd.to_path_buf()
        } else {
            self.ctx.cfg.home.clone()
        };
        let w = self
            .ctx
            .tmux
            .new_window(&session, &cwd, &argv, Some(name))
            .map_err(err)?;
        if jump && client.is_some() {
            self.ctx
                .tmux
                .jump_to_pane(&w.pane_id, client)
                .map_err(err)?;
        }
        Ok(w)
    }

    fn window_json(w: &tmux::NewWindow) -> Value {
        json!({ "window": w.window_id, "pane": w.pane_id })
    }
}

// ---- jumping in and starting work (J-1 … J-5) ----------------------------------

/// Every session row of the snapshot: sections, repos, untracked panes.
fn all_sessions(snap: &Snapshot) -> impl Iterator<Item = &model::Session> {
    let in_sections = snap.sections.iter().flat_map(|s| s.sessions.iter());
    let in_repos = snap
        .repos
        .iter()
        .flat_map(|r| r.sessions.iter().chain(r.untracked.iter()));
    in_sections.chain(in_repos)
}

/// Every worktree of `repo` (its root) the snapshot shows as landed (C-11).
fn landed_in_repo(snap: &Snapshot, repo: &str) -> Vec<String> {
    let repo = canon(repo);
    let from_sessions = all_sessions(snap).flat_map(|s| s.worktrees.iter());
    let idle = snap.repos.iter().flat_map(|r| r.idle.iter());
    let mut out: Vec<String> = Vec::new();
    for w in from_sessions.chain(idle).filter(|w| w.landed) {
        let root = collect::repo_root_of(Path::new(&w.path)).map(|r| canon(&r.to_string_lossy()));
        if root.as_deref() == Some(repo.as_str()) && !out.contains(&w.path) {
            out.push(w.path.clone());
        }
    }
    out
}

/// The one session whose own worktree is `path`: the plan of a whole repo
/// counts it as the owner (closing it comes first, C-4), not as another
/// session in the way. None when asked for something else or when several
/// sessions share it.
fn sole_owner<'a>(snap: &'a Snapshot, path: &str, wanted: bool) -> Option<&'a str> {
    if !wanted {
        return None;
    }
    let mut owners = all_sessions(snap)
        .filter(|s| facts_own(&canon(&s.cwd)).as_deref() == Some(path))
        .map(|s| s.id.as_str());
    let first = owners.next()?;
    owners.next().is_none().then_some(first)
}

fn find_session<'a>(snap: &'a Snapshot, id: &str) -> Option<&'a model::Session> {
    all_sessions(snap).find(|s| s.id == id)
}

impl Shared {
    fn jump(&self, id: &str, client: Option<&str>) -> Result<Value, String> {
        let snap = self.current();
        let s = find_session(&snap, id).ok_or_else(|| format!("unknown session {id}"))?;
        if let Some(p) = &s.pane {
            self.ctx.tmux.jump_to_pane(p, client).map_err(err)?;
            return Ok(json!({ "pane": p }));
        }
        if s.background {
            return self.attach_background(s, client);
        }
        Err("session has neither a pane nor a background id to jump to".into())
    }

    /// A background session opens its harness's attach command in a window (J-2).
    fn attach_background(&self, s: &model::Session, client: Option<&str>) -> Result<Value, String> {
        let h =
            harness::by_name(&s.harness).ok_or_else(|| format!("unknown harness {}", s.harness))?;
        let bg = self
            .ctx
            .tmux
            .background_sessions()
            .map_err(err)?
            .into_iter()
            .find(|b| b.session_id == s.id)
            .ok_or("background session not found")?;
        let argv = h
            .attach(&bg.id)
            .ok_or_else(|| format!("{} has no background sessions", s.harness))?;
        let w = self.open(
            client,
            Path::new(&s.cwd),
            keep_open(argv),
            &h.short_id(&s.id),
            true,
        )?;
        Ok(Self::window_json(&w))
    }

    fn jump_pane(&self, pane: &str, client: Option<&str>) -> Result<Value, String> {
        self.ctx.tmux.jump_to_pane(pane, client).map_err(err)?;
        Ok(json!({ "pane": pane }))
    }

    /// J-5: a stopped conversation in a window named with its short id.
    fn resume(
        &self,
        harness: &str,
        id: &str,
        cwd: &str,
        client: Option<&str>,
    ) -> Result<Value, String> {
        let h = self.installed_harness(harness)?;
        let w = self.open(
            client,
            Path::new(cwd),
            keep_open(h.resume(id)),
            &h.short_id(id),
            true,
        )?;
        Ok(Self::window_json(&w))
    }

    fn installed_harness(&self, name: &str) -> Result<&'static dyn harness::Harness, String> {
        let h = harness::by_name(name).ok_or_else(|| format!("unknown harness \"{name}\""))?;
        if !self.current().installed.iter().any(|i| i == name) {
            return Err(format!("{} is not installed", h.executable()));
        }
        Ok(h)
    }

    /// J-4: continue the worktree's last harness, else the default; stays in the background.
    fn start(
        &self,
        worktree: &str,
        harness: Option<&str>,
        new_conversation: bool,
        client: Option<&str>,
    ) -> Result<Value, String> {
        let last = last_harness(&self.current(), worktree);
        let name = harness
            .map(str::to_string)
            .or_else(|| last.clone())
            .unwrap_or_else(|| crate::harness::DEFAULT.to_string());
        let h = self.installed_harness(&name)?;
        let folder = collect::base_name(worktree);
        let argv = if new_conversation || last.as_deref() != Some(name.as_str()) {
            h.start(&format!("{folder}-{}", hex6()))
        } else {
            h.continue_cmd()
        };
        let w = self.open(client, Path::new(worktree), keep_open(argv), &folder, false)?;
        self.request(Kind::Refresh, None, false);
        Ok(Self::window_json(&w))
    }

    /// J-3: a worktree on a new branch, the harness started in a new window, then jump there.
    fn new_worktree(
        &self,
        repo: &str,
        branch: &str,
        harness: Option<&str>,
        client: Option<&str>,
    ) -> Result<Value, String> {
        if branch.trim().is_empty() {
            return Err("the branch name is empty".into());
        }
        let root = self.resolve_repo(repo)?;
        let name = harness.unwrap_or(crate::harness::DEFAULT);
        let h = self.installed_harness(name)?;
        let path = self.make_worktree(&root, branch)?;
        let label = format!("{branch}-{}", hex6());
        {
            let mut names = lock(&self.ctx.names);
            names.set(&path, &label);
            store::save_names_to(&self.ctx.cfg.data_dir, &names).map_err(err)?;
        }
        let w = self.open(
            client,
            Path::new(&path),
            keep_open(h.start(&label)),
            branch,
            true,
        )?;
        self.request(Kind::Refresh, None, false);
        Ok(json!({ "worktree": path, "window": w.window_id, "pane": w.pane_id }))
    }

    /// A repo given as its path or its folder name.
    fn resolve_repo(&self, repo: &str) -> Result<PathBuf, String> {
        if Path::new(repo).is_dir() {
            return Ok(PathBuf::from(repo));
        }
        let snap = self.current();
        snap.repos
            .iter()
            .find(|r| r.name == repo || r.root.as_deref() == Some(repo))
            .and_then(|r| r.root.clone())
            .map(PathBuf::from)
            .ok_or_else(|| format!("unknown repo {repo}"))
    }

    /// `wt switch -c` when wt is installed, else `git worktree add` (J-3).
    fn make_worktree(&self, root: &Path, branch: &str) -> Result<String, String> {
        let opts = || RunOpts {
            cwd: Some(root.to_path_buf()),
            timeout: Some(Duration::from_secs(60)),
            ..RunOpts::default()
        };
        match self
            .ctx
            .runner
            .run(&["wt", "switch", "-c", "--no-cd", branch], opts())
        {
            Ok(o) if o.ok() => {
                let list = git::worktrees(&self.ctx.runner, root).map_err(err)?;
                return list
                    .into_iter()
                    .find(|w| w.branch.as_deref() == Some(branch))
                    .map(|w| w.path)
                    .ok_or_else(|| "wt made no worktree for that branch".to_string());
            }
            Ok(o) => return Err(format!("wt: {}", o.stderr.trim())),
            Err(crate::proc::RunError::NotFound(_)) => {
                self.ctx
                    .message_once("wt is not installed: new worktrees use git worktree add");
            }
            Err(e) => return Err(err(e)),
        }
        let folder = collect::base_name(&root.to_string_lossy());
        let dir = root
            .parent()
            .unwrap_or(root)
            .join(format!("{folder}.{}", branch.replace('/', "-")));
        let dir_s = dir.to_string_lossy().into_owned();
        let o = self
            .ctx
            .runner
            .run(&["git", "worktree", "add", &dir_s, "-b", branch], opts())
            .map_err(err)?;
        if !o.ok() {
            return Err(format!("git: {}", o.stderr.trim()));
        }
        Ok(canon(&dir_s))
    }
}

/// The harness of a worktree's newest conversation, from the snapshot.
fn last_harness(snap: &Snapshot, worktree: &str) -> Option<String> {
    let idle = snap
        .repos
        .iter()
        .flat_map(|r| r.idle.iter())
        .find(|w| w.path == worktree)
        .and_then(|w| w.last_harness.clone());
    idle.or_else(|| {
        snap.all_sessions
            .iter()
            .flatten()
            .flat_map(|r| r.worktrees.iter())
            .find(|w| w.path == worktree)
            .and_then(|w| w.conversations.first())
            .map(|c| c.harness.clone())
    })
}

// ---- review and notes (R-1 … R-7) ---------------------------------------------------

impl Shared {
    /// R-1: the diff against the merge base, parsed, with the owner's notes.
    fn review(&self, worktree: &str, owner: Option<&str>) -> Result<Value, String> {
        let dir = Path::new(worktree);
        let rb = git::review_base(&self.ctx.runner, dir).map_err(err)?;
        let text = git::review_diff(&self.ctx.runner, dir, &rb.base).map_err(err)?;
        let files = to_json(&crate::diff::parse_diff(&text))?;
        let mine: Vec<Note> = owner
            .map(notes::load)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.worktree == notes::canon_path(worktree))
            .collect();
        to_json(&model::Review {
            worktree: worktree.to_string(),
            base: rb.base,
            target: Some(rb.target),
            files,
            notes: to_json(&mine)?,
        })
    }

    /// R-1 `e`: `file` at `line` in the editor, in a new window of the client's
    /// session, and jump there. `editor` is `$EDITOR` of the server.
    fn open_file(
        &self,
        worktree: &str,
        file: &str,
        line: u32,
        client: Option<&str>,
        editor: Option<&str>,
    ) -> Result<Value, String> {
        let dir = Path::new(worktree);
        let rel = file_in_worktree(dir, file)?;
        let argv = editor_argv(editor, line, &rel);
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
        let w = self.open(client, dir, argv, &name, true)?;
        Ok(Self::window_json(&w))
    }

    /// R-3: nvim with diffview in a new window.
    fn side_by_side(&self, worktree: &str, client: Option<&str>) -> Result<Value, String> {
        let rb = git::review_base(&self.ctx.runner, Path::new(worktree)).map_err(err)?;
        let argv = vec![
            "nvim".to_string(),
            "-c".to_string(),
            format!("DiffviewOpen {}", rb.base),
        ];
        let name = format!("diff-{}", collect::base_name(worktree));
        let w = self.open(client, Path::new(worktree), argv, &name, true)?;
        Ok(Self::window_json(&w))
    }

    fn add_note(&self, owner: &str, note: Note) -> Result<Value, String> {
        {
            let _g = lock(&self.notes_lock);
            notes::add(owner, note)?;
        }
        self.request(Kind::Rebuild, Some("notes"), true);
        Ok(json!({}))
    }

    /// R-7: paste the notes into a finished session's pane, then clear them.
    fn send_notes(&self, id: &str, force: bool) -> Result<Value, String> {
        {
            let _g = lock(&self.notes_lock);
            let snap = self.current();
            let s = find_session(&snap, id).ok_or_else(|| format!("unknown session {id}"))?;
            if s.state != State::Done && !force {
                return Err(format!("session is {}; send anyway?", state_word(s.state)));
            }
            let pane = s.pane.as_deref().ok_or("session has no pane to send to")?;
            let all = notes::load(id);
            let msg = notes::message(&all, None).ok_or_else(|| format!("no notes for {id}"))?;
            self.ctx.tmux.send_notes(pane, &msg).map_err(err)?;
            notes::clear(id)?;
        }
        self.request(Kind::Rebuild, Some("notes"), true);
        Ok(json!({}))
    }
}

fn state_word(s: State) -> &'static str {
    match s {
        State::Input => "input",
        State::Done => "done",
        State::Working => "working",
        State::Untracked => "untracked",
    }
}

// ---- cleanup (C-1 … C-4) --------------------------------------------------------------

impl Shared {
    /// Re-read facts and tmux so cleanup decisions don't use a stale snapshot.
    /// Not a full forced refresh: it skips `gh` and history.
    fn refresh_live(&self) {
        let mut c = lock(&self.collector);
        let due = Due {
            live: true,
            force: false,
            subscribed: true,
            rebuild: true,
        };
        if let Some(what) = c.poll_light(&due) {
            self.publish(&c, &what);
        }
    }

    /// The last fetched PR of the branch checked out in `path`; for a merged
    /// one its head commit is asked of `gh` (C-2, CL-7, CL-9).
    fn pr_info(&self, path: &str) -> Option<git::PrInfo> {
        let r = &self.ctx.runner;
        let repo = git::github_repo(r, Path::new(path))?;
        let branch = git::worktrees(r, Path::new(path))
            .ok()?
            .into_iter()
            .find(|w| collect::canon(&w.path) == canon(path))?
            .branch?;
        let kind = {
            let cache = lock(&self.ctx.prs);
            cache
                .get(&repo)?
                .iter()
                .find(|p| p.branch == branch)?
                .kind
                .clone()
        };
        let state = git::pr_state(&kind);
        let head_oid = (state == "MERGED")
            .then(|| git::merged_head(r, &repo, &branch))
            .flatten();
        Some(git::PrInfo {
            state: state.to_string(),
            head_oid,
        })
    }

    /// Whether the worktree can go, with another live session in it counted (C-2).
    fn verdict(&self, snap: &Snapshot, path: &str, own_session: Option<&str>) -> git::Verdict {
        let cpath = canon(path);
        let path = Path::new(&cpath);
        if !path.exists() {
            return git::Verdict {
                removable: false,
                reason: "folder already removed".into(),
            };
        }
        let others = all_sessions(snap)
            .filter(|s| Some(s.id.as_str()) != own_session)
            .any(|s| is_within(&canon(&s.cwd), &cpath));
        let pr = self.pr_info(&cpath);
        git::cleanup_check(&self.ctx.runner, path, pr.as_ref(), others)
    }

    /// The worktrees offered for a session: its own, then the edited ones (C-1, V2-16).
    fn session_candidates(&self, s: &model::Session) -> Vec<(String, model::How)> {
        let cwd = canon(&s.cwd);
        let own = facts_own(&cwd);
        let mut out: Vec<(String, model::How)> =
            own.iter().map(|o| (o.clone(), model::How::Own)).collect();
        let touched = crate::facts::read_touched(&self.ctx.cfg.state_dir);
        let t = touched.into_iter().find(|t| t.session_id == s.id);
        for (p, touch) in t.iter().flat_map(|t| t.paths.iter()) {
            let p = canon(p);
            if touch.how == crate::facts::How::Edited && !out.iter().any(|(o, _)| *o == p) {
                out.push((p, model::How::Edited));
            }
        }
        out
    }

    /// C-1, C-11: the plan for one session, one worktree or every landed worktree of a repo.
    fn cleanup_plan(
        &self,
        session: Option<&str>,
        worktree: Option<&str>,
        repo: Option<&str>,
    ) -> Result<Value, String> {
        self.refresh_live();
        let snap = self.current();
        let (cands, own_session, can_close) = match (session, worktree, repo) {
            (Some(id), None, None) => {
                let s = find_session(&snap, id).ok_or_else(|| format!("unknown session {id}"))?;
                (self.session_candidates(s), Some(id), s.pane.is_some())
            }
            (None, Some(w), None) => (vec![(w.to_string(), model::How::Own)], None, false),
            (None, None, Some(root)) => {
                let paths = landed_in_repo(&snap, root);
                let cands = paths.into_iter().map(|p| (p, model::How::Own)).collect();
                (cands, None, false)
            }
            _ => return Err("give exactly one of session, worktree and repo".into()),
        };
        let items: Vec<model::CleanupItem> = cands
            .into_iter()
            .map(|(path, how)| {
                let own_session = own_session.or_else(|| sole_owner(&snap, &path, repo.is_some()));
                let v = self.verdict(&snap, &path, own_session);
                model::CleanupItem {
                    worktree: path,
                    how,
                    removable: v.removable,
                    reason: v.reason,
                }
            })
            .collect();
        let any = items.iter().any(|i| i.removable);
        let nothing = (!any && !can_close).then(|| match items.as_slice() {
            [] => "nothing to clean up: it has no worktree".to_string(),
            _ => "nothing can be removed: see the reasons".to_string(),
        });
        to_json(&model::CleanupPlan {
            items,
            can_close_session: can_close,
            nothing,
        })
    }

    /// C-3, C-4: remove what is still removable; the session's own worktree
    /// only after its pane is closed.
    fn cleanup_run(
        &self,
        session: Option<&str>,
        worktrees: &[String],
        close_session: bool,
    ) -> Result<Value, String> {
        // The snapshot may predate a harness that just started in a worktree.
        self.refresh_live();
        let snap = self.current();
        let s = match session {
            Some(id) => {
                Some(find_session(&snap, id).ok_or_else(|| format!("unknown session {id}"))?)
            }
            None => None,
        };
        let own = s.and_then(|s| facts_own(&canon(&s.cwd)));
        let pane = s.and_then(|s| s.pane.clone());
        let mut closed = false;
        let mut results = Vec::new();
        for w in worktrees {
            let cw = canon(w);
            let v = self.verdict(&snap, &cw, session);
            let mut r = json!({ "worktree": w, "removed": false, "reason": v.reason });
            if v.removable {
                let is_own = own.as_deref() == Some(cw.as_str());
                if is_own && !self.close_for_removal(pane.as_deref(), &mut closed) {
                    r["reason"] = json!("kept: its session's pane could not be closed");
                } else {
                    r = self.remove_one(&cw);
                }
            }
            results.push(r);
        }
        if close_session && !closed {
            self.close_for_removal(pane.as_deref(), &mut closed);
        }
        self.request(Kind::Refresh, None, false);
        let removed = results.iter().filter(|r| r["removed"] == true).count();
        let message = summarize(&results, closed);
        Ok(json!({ "message": message, "removed": removed, "results": results }))
    }

    /// Closes the pane once (C-4); false when there is none or closing fails.
    fn close_for_removal(&self, pane: Option<&str>, closed: &mut bool) -> bool {
        if *closed {
            return true;
        }
        match pane {
            Some(p) if self.ctx.tmux.close_pane(p).is_ok() => {
                *closed = true;
                true
            }
            _ => false,
        }
    }

    fn remove_one(&self, path: &str) -> Value {
        match git::cleanup_remove(&self.ctx.runner, Path::new(path)) {
            Ok(o) => json!({
                "worktree": path,
                "removed": o.removed,
                "branch_deleted": o.branch_deleted,
                "reason": o.note.unwrap_or_default(),
            }),
            Err(e) => json!({ "worktree": path, "removed": false, "reason": e.to_string() }),
        }
    }
}

/// The worktree a folder is in.
fn facts_own(cwd: &str) -> Option<String> {
    crate::facts::worktree_root(Path::new(cwd)).map(|p| canon(&p.to_string_lossy()))
}

/// One line for the status line: what went, what stayed and why.
fn summarize(results: &[Value], closed: bool) -> String {
    let removed = results.iter().filter(|r| r["removed"] == true).count();
    let mut parts = vec![format!("removed {removed}")];
    for r in results {
        let reason = r["reason"].as_str().unwrap_or("");
        if r["removed"] == true && !reason.is_empty() {
            parts.push(reason.to_string());
        } else if r["removed"] != true {
            let name = collect::base_name(r["worktree"].as_str().unwrap_or(""));
            parts.push(format!("kept {name}: {reason}"));
        }
    }
    if closed {
        parts.push("closed the session".into());
    }
    parts.join(", ")
}

// ---- stats (P-4) -------------------------------------------------------------------------

/// CPU seconds from `ps -o time=`: `[[dd-]hh:]mm:ss[.cc]`.
fn parse_cpu(s: &str) -> Option<f64> {
    let s = s.trim();
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.parse::<f64>().ok()?, r),
        None => (0.0, s),
    };
    let mut secs = 0.0;
    for part in rest.split(':') {
        secs = secs * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(days * 86400.0 + secs)
}

impl Shared {
    fn own_cpu(&self) -> Option<f64> {
        let pid = std::process::id().to_string();
        let o = self
            .ctx
            .runner
            .run(&["ps", "-o", "time=", "-p", &pid], RunOpts::default())
            .ok()?;
        o.ok().then(|| parse_cpu(&o.stdout)).flatten()
    }

    fn stats(&self) -> Value {
        let stages: Vec<Value> = self
            .ctx
            .stage_timings()
            .into_iter()
            .map(|(name, runs, ms)| json!({ "name": name, "runs": runs, "total_ms": ms }))
            .collect();
        json!({
            "pid": std::process::id(),
            "build": paths::build(),
            "uptime_s": self.started.elapsed().as_secs(),
            "cpu_s": self.own_cpu(),
            "subscribers": lock(&self.subs).iter().filter(|s| s.alive.load(Ordering::Relaxed)).count(),
            "stages": stages,
            "commands": self.ctx.runner.stats(),
        })
    }
}

// ---- the small clients: stop, status, stats, connect ---------------------------------------

/// Sends one request and reads its response.
pub(crate) fn call_once(socket: &Path, call: Call) -> Result<Response, String> {
    let mut s = UnixStream::connect(socket).map_err(err)?;
    s.set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(err)?;
    let req = Request { id: 1, call };
    let mut line = serde_json::to_string(&req).map_err(err)?;
    line.push('\n');
    s.write_all(line.as_bytes()).map_err(err)?;
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).map_err(err)?;
    serde_json::from_str(&reply).map_err(err)
}

fn no_server(socket: &Path) -> i32 {
    eprintln!("slipway: no server on {}", socket.display());
    1
}

/// `slipway stop` (spec A-6).
pub fn cmd_stop() -> i32 {
    let socket = paths::socket();
    if call_once(&socket, Call::Stop).is_err() {
        return no_server(&socket);
    }
    for _ in 0..30 {
        if !socket.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("slipway: server stopped");
    0
}

/// `slipway status [--json]` (spec A-6).
pub fn cmd_status(json: bool) -> i32 {
    let socket = paths::socket();
    let running = UnixStream::connect(&socket).is_ok();
    let server_build = if running {
        call_once(&socket, Call::Stats)
            .ok()
            .and_then(|r| r.result)
            .and_then(|v| v.get("build").and_then(Value::as_u64))
    } else {
        None
    };
    let tools: Vec<(&str, bool)> = ["tmux", "git", "gh", "wt", "claude", "pi"]
        .into_iter()
        .map(|t| (t, on_path(t)))
        .collect();
    if json {
        let tool_map: serde_json::Map<String, Value> = tools
            .iter()
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect();
        let out = json!({
            "running": running,
            "socket": socket.display().to_string(),
            "build": paths::build(),
            "server_build": server_build,
            "tools": tool_map,
            "state_dir": paths::state_dir().display().to_string(),
            "data_dir": paths::data_dir().display().to_string(),
            "home": paths::home().display().to_string(),
            "tmux_socket": std::env::var("SLIPWAY_TMUX_SOCKET").ok().filter(|s| !s.is_empty()),
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else if running {
        println!("slipway: server running on {}", socket.display());
        let missing: Vec<&str> = tools
            .iter()
            .filter(|(_, ok)| !ok)
            .map(|(name, _)| *name)
            .collect();
        let build = server_build.map_or_else(|| "unknown".to_string(), |b| b.to_string());
        println!("  build {} (server {build})", paths::build());
        if !missing.is_empty() {
            println!("  missing tools: {}", missing.join(", "));
        }
    } else {
        println!("slipway: no server on {}", socket.display());
    }
    if running { 0 } else { 1 }
}

/// `slipway connect`: stdin/stdout ↔ the socket (spec A-4). Ends when either side closes.
pub fn cmd_connect() -> i32 {
    let socket = paths::socket();
    if let Ok(Some(note)) = crate::client::replace_older_server(&socket) {
        eprintln!("slipway: {note}");
    }
    let Ok(stream) = UnixStream::connect(&socket) else {
        return no_server(&socket);
    };
    let (Ok(mut to_server), Ok(mut from_server)) = (stream.try_clone(), stream.try_clone()) else {
        eprintln!("slipway: cannot duplicate the socket");
        return 1;
    };
    // End of input only half-closes the socket: the server still answers
    // what was sent, then closes, and that ends the bridge.
    let (tx2, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to_server);
        let _ = to_server.shutdown(std::net::Shutdown::Write);
    });
    std::thread::spawn(move || {
        let mut out = std::io::stdout();
        let mut buf = [0u8; 8192];
        while let Ok(n) = from_server.read(&mut buf) {
            if n == 0 || out.write_all(&buf[..n]).and_then(|_| out.flush()).is_err() {
                break;
            }
        }
        let _ = tx2.send(());
    });
    let _ = rx.recv();
    0
}

/// `slipway stats`: what the server spends (spec P-4).
pub fn cmd_stats() -> i32 {
    let socket = paths::socket();
    let Ok(resp) = call_once(&socket, Call::Stats) else {
        return no_server(&socket);
    };
    let Some(v) = resp.result.filter(|_| resp.ok) else {
        eprintln!("slipway: {}", resp.error.unwrap_or_default());
        return 1;
    };
    print!("{}", format_stats(&v));
    0
}

fn format_stats(v: &Value) -> String {
    let num = |k: &str| v[k].as_u64().unwrap_or(0);
    let cpu = v["cpu_s"]
        .as_f64()
        .map_or("?".to_string(), |c| format!("{c:.2} s"));
    let mut out = format!(
        "server pid {}, up {} s, cpu {}, {} subscribed\n\n",
        num("pid"),
        num("uptime_s"),
        cpu,
        num("subscribers")
    );
    out.push_str(&format!(
        "{:<16} {:>6} {:>10}\n",
        "stage", "runs", "total ms"
    ));
    for s in v["stages"].as_array().into_iter().flatten() {
        let n = |k: &str| s[k].as_u64().unwrap_or(0);
        out.push_str(&format!(
            "{:<16} {:>6} {:>10}\n",
            s["name"].as_str().unwrap_or("?"),
            n("runs"),
            n("total_ms")
        ));
    }
    out.push_str(&format!(
        "\n{:<16} {:>6} {:>10} {:>9} {:>9}\n",
        "command", "count", "total ms", "timeouts", "failures"
    ));
    for c in v["commands"].as_array().into_iter().flatten() {
        let n = |k: &str| c[k].as_u64().unwrap_or(0);
        out.push_str(&format!(
            "{:<16} {:>6} {:>10} {:>9} {:>9}\n",
            c["name"].as_str().unwrap_or("?"),
            n("count"),
            n("total_ms"),
            n("timeouts"),
            n("failures")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let o = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    struct Env {
        _dir: tempfile::TempDir,
        root: PathBuf,
        cfg: Config,
    }

    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cfg = Config {
            socket: root.join("a.sock"),
            state_dir: root.join("state"),
            data_dir: root.join("data"),
            home: root.join("home"),
            tmux_socket: Some("slipway-test-none".into()),
        };
        std::fs::create_dir_all(&cfg.state_dir).unwrap();
        std::fs::create_dir_all(&cfg.home).unwrap();
        Env {
            _dir: dir,
            root,
            cfg,
        }
    }

    /// A repo with one commit on main, a worktree with an untracked file
    /// (feat), a clean merged one (done) and an idle one (idle).
    fn repo(root: &Path) -> PathBuf {
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "a\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "a"]);
        for b in ["feat", "done", "idle"] {
            let wt = root.join(format!("repo.{b}"));
            git(
                &repo,
                &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", b],
            );
        }
        std::fs::write(root.join("repo.feat/new.txt"), "x\n").unwrap();
        // done really landed: work committed on it, merged into main (C-11).
        let done = root.join("repo.done");
        std::fs::write(done.join("d.txt"), "d\n").unwrap();
        git(&done, &["add", "."]);
        git(&done, &["commit", "-qm", "d"]);
        git(&repo, &["merge", "-q", "--ff-only", "done"]);
        repo
    }

    fn session(env: &Env, id: &str, state: &str, cwd: &Path, since: i64, pane: &str) {
        let v = json!({"session_id": id, "state": state, "cwd": cwd, "since": since,
            "title": format!("title {id}"), "tmux_pane": pane});
        std::fs::write(env.cfg.state_dir.join(id), v.to_string()).unwrap();
    }

    struct Client {
        out: UnixStream,
        rd: BufReader<UnixStream>,
        next: u64,
    }

    impl Client {
        fn connect(socket: &Path) -> Client {
            for _ in 0..100 {
                if let Ok(s) = UnixStream::connect(socket) {
                    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                    return Client {
                        rd: BufReader::new(s.try_clone().unwrap()),
                        out: s,
                        next: 1,
                    };
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("no server");
        }

        fn line(&mut self) -> Option<Value> {
            let mut l = String::new();
            self.rd.read_line(&mut l).ok()?;
            serde_json::from_str(&l).ok()
        }

        fn call(&mut self, call: Call) -> Response {
            let req = Request {
                id: self.next,
                call,
            };
            self.next += 1;
            writeln!(self.out, "{}", serde_json::to_string(&req).unwrap()).unwrap();
            loop {
                let v = self.line().expect("response");
                if v.get("event").is_none() {
                    return serde_json::from_value(v).unwrap();
                }
            }
        }

        fn snapshot(&mut self) -> Snapshot {
            let r = self.call(Call::Snapshot);
            serde_json::from_value(r.result.unwrap()).unwrap()
        }
    }

    fn start(cfg: &Config) -> std::thread::JoinHandle<()> {
        let cfg = cfg.clone();
        std::thread::spawn(move || {
            serve(cfg).unwrap();
        })
    }

    #[test]
    fn snapshot_events_cleanup_and_stop() {
        let env = env();
        let repo = repo(&env.root);
        let feat = env.root.join("repo.feat");
        let done = env.root.join("repo.done");
        let plain = env.root.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        session(&env, "s1", "done", &feat, 100, "");
        session(&env, "s2", "input", &repo, 50, "");
        session(&env, "s3", "working", &plain, 10, "");
        let handle = start(&env.cfg);
        let mut c = Client::connect(&env.cfg.socket);

        let snap = c.snapshot();
        assert_eq!(snap.repos[0].name, "repo");
        let ids: Vec<&str> = snap.repos[0]
            .sessions
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, ["s2", "s1"], "input before done (SB-13)");
        let s1 = &snap.repos[0].sessions[1];
        assert_eq!(s1.title, "title s1");
        assert_eq!(s1.worktrees.len(), 1);
        assert!(s1.worktrees[0].changes);
        assert_eq!(s1.worktrees[0].how, model::How::Own);
        assert_eq!(s1.worktrees[0].branch.as_deref(), Some("feat"));
        let idle: Vec<&str> = snap.repos[0].idle.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(idle, ["repo.done", "repo.idle"]);
        assert!(snap.repos.iter().any(|r| r.name == "plain (not a repo)"));
        assert!(snap.all_sessions.is_none() && snap.all_sessions_folded);

        // Events say what changed after the facts change (A-2, A-5).
        assert!(c.call(Call::Subscribe).ok);
        while let Some(v) = c.line() {
            if v["what"]
                .as_array()
                .is_some_and(|w| w.iter().any(|x| x == "prs"))
            {
                break;
            }
            if v["what"] == json!(["worktrees"]) {
                break;
            }
        }
        session(&env, "s4", "done", &repo, 5, "");
        loop {
            let v = c.line().expect("event");
            if v["what"]
                .as_array()
                .is_some_and(|w| w.iter().any(|x| x == "sessions"))
            {
                break;
            }
        }
        assert_eq!(c.snapshot().repos[0].sessions.len(), 3);

        // Sections (SEC-1) and folds persist in the data dir.
        assert!(
            c.call(Call::SectionNew {
                name: "work".into()
            })
            .ok
        );
        assert!(
            c.call(Call::SectionMove {
                session: "s1".into(),
                section: Some("work".into())
            })
            .ok
        );
        let snap = c.snapshot();
        assert_eq!(snap.sections[0].sessions[0].id, "s1");
        assert!(!snap.repos[0].sessions.iter().any(|s| s.id == "s1"));
        assert!(env.cfg.data_dir.join("sections.json").exists());

        // Cleanup plans (C-1, C-2): the untracked file keeps feat.
        let plan = c.call(Call::CleanupPlan {
            session: Some("s1".into()),
            worktree: None,
            repo: None,
        });
        let plan: model::CleanupPlan = serde_json::from_value(plan.result.unwrap()).unwrap();
        assert!(!plan.items[0].removable, "{plan:?}");
        assert!(plan.items[0].reason.contains("uncommitted"));
        let r = c.call(Call::CleanupPlan {
            session: None,
            worktree: Some(done.to_string_lossy().into()),
            repo: None,
        });
        let plan: model::CleanupPlan = serde_json::from_value(r.result.unwrap()).unwrap();
        assert!(plan.items[0].removable, "{plan:?}");
        // C-11: the snapshot says which worktrees landed; the repo plan lists them.
        let snap = c.snapshot();
        let landed: Vec<&str> = snap.repos[0]
            .idle
            .iter()
            .filter(|w| w.landed)
            .map(|w| w.name.as_str())
            .collect();
        assert!(landed.contains(&"repo.done"), "{landed:?}");
        let r = c.call(Call::CleanupPlan {
            session: None,
            worktree: None,
            repo: Some(repo.to_string_lossy().into()),
        });
        let plan: model::CleanupPlan = serde_json::from_value(r.result.unwrap()).unwrap();
        let names: Vec<String> = plan
            .items
            .iter()
            .map(|i| collect::base_name(&i.worktree))
            .collect();
        assert!(names.contains(&"repo.done".to_string()), "{plan:?}");
        assert!(
            plan.items
                .iter()
                .find(|i| i.worktree.ends_with("repo.done"))
                .unwrap()
                .removable
        );
        let r = c.call(Call::CleanupPlan {
            session: Some("s1".into()),
            worktree: None,
            repo: Some("x".into()),
        });
        assert!(r.error.is_some());
        let r = c.call(Call::CleanupRun {
            session: None,
            worktrees: vec![done.to_string_lossy().into()],
            close_session: false,
        });
        let result = r.result.unwrap();
        assert_eq!(result["removed"], 1, "{result}");
        assert!(result["message"].as_str().unwrap().starts_with("removed 1"));
        assert!(!done.exists());

        // Notes: sending needs a done session unless forced (R-7).
        let r = c.call(Call::SendNotes {
            session: "s2".into(),
            force: false,
        });
        assert!(r.error.unwrap().contains("session is input"));

        assert!(c.call(Call::Stop).ok);
        handle.join().unwrap();
        assert!(!env.cfg.socket.exists());
    }

    #[test]
    fn a_second_server_is_refused_and_a_stale_socket_is_replaced() {
        let env = env();
        std::fs::write(&env.cfg.socket, "").unwrap();
        let handle = start(&env.cfg);
        let mut c = Client::connect(&env.cfg.socket);
        assert!(c.snapshot().repos.is_empty());
        assert!(matches!(
            serve(env.cfg.clone()),
            Err(ServeError::Running(_))
        ));
        let stats = c.call(Call::Stats).result.unwrap();
        assert!(stats["stages"].is_array());
        assert!(format_stats(&stats).contains("stage"));
        assert!(c.call(Call::Stop).ok);
        handle.join().unwrap();
    }

    #[test]
    fn panes_come_from_tmux() {
        if Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let mut env = env();
        let name = format!("slipway-test-{}", std::process::id());
        let tmux = |args: &[&str]| {
            let o = Command::new("tmux")
                .args(["-L", &name])
                .args(args)
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        tmux(&["new-session", "-d", "-s", "t", "sleep 30"]);
        let pane = tmux(&["list-panes", "-a", "-F", "#{pane_id}"]);
        env.cfg.tmux_socket = Some(name.clone());
        let repo = repo(&env.root);
        session(&env, "real", "done", &repo, 2, &pane);
        session(&env, "gone", "done", &repo, 1, "%9999");
        let handle = start(&env.cfg);
        let mut c = Client::connect(&env.cfg.socket);
        let snap = c.snapshot();
        let by_id = |id: &str| {
            snap.repos[0]
                .sessions
                .iter()
                .find(|s| s.id == id)
                .cloned()
                .unwrap()
        };
        assert_eq!(by_id("real").pane.as_deref(), Some(pane.as_str()));
        assert_eq!(by_id("gone").pane, None);
        assert!(
            c.call(Call::JumpPane {
                pane: "nope".into(),
                client: None
            })
            .error
            .is_some()
        );
        assert!(c.call(Call::Stop).ok);
        handle.join().unwrap();
        tmux(&["kill-server"]);
    }

    #[test]
    fn watching_a_pane_streams_output_over_the_socket() {
        if Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let mut env = env();
        let name = format!("slipway-stream-{}", std::process::id());
        let tmux = |args: &[&str]| {
            let o = Command::new("tmux")
                .args(["-L", &name])
                .args(args)
                .env_remove("TMUX")
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        tmux(&[
            "new-session",
            "-d",
            "-s",
            "t",
            "-x",
            "90",
            "-y",
            "25",
            "cat",
        ]);
        env.cfg.tmux_socket = Some(name.clone());
        let handle = start(&env.cfg);
        let mut c = Client::connect(&env.cfg.socket);
        let r = c.call(Call::Watch { pane: "%0".into() });
        assert!(r.ok, "{:?}", r.error);
        let screen: model::PaneScreen = serde_json::from_value(r.result.unwrap()).unwrap();
        assert_eq!(
            (screen.pane.as_str(), screen.cols, screen.rows),
            ("%0", 90, 25)
        );
        let typed = crate::stream::base64_encode(b"over the wire\r");
        // `call` skips events, so write the request and read the lines here.
        let req = Request {
            id: 99,
            call: Call::Keys {
                pane: "%0".into(),
                data: typed,
            },
        };
        writeln!(c.out, "{}", serde_json::to_string(&req).unwrap()).unwrap();
        let (mut seen, mut answered) = (Vec::new(), false);
        while !answered || !String::from_utf8_lossy(&seen).contains("over the wire") {
            let v = c.line().expect("a line");
            if v.get("event").is_none() {
                assert_eq!(
                    (v["id"].as_u64(), v["ok"].as_bool()),
                    (Some(99), Some(true))
                );
                answered = true;
                continue;
            }
            assert_eq!(
                (v["event"].as_str(), v["pane"].as_str()),
                (Some("output"), Some("%0"))
            );
            seen.extend(crate::stream::base64_decode(v["data"].as_str().unwrap()).unwrap());
        }
        assert!(
            c.call(Call::Keys {
                pane: "nope".into(),
                data: "YQ==".into()
            })
            .error
            .is_some()
        );
        assert!(
            c.call(Call::Resize {
                pane: "%0".into(),
                cols: 70,
                rows: 20
            })
            .ok
        );
        assert_eq!(
            tmux(&["display-message", "-p", "-t", "%0", "#{window_width}"]),
            "70"
        );
        assert!(c.call(Call::Unwatch { pane: "%0".into() }).ok);
        let mut gone = false;
        for _ in 0..100 {
            if tmux(&["list-clients"]).is_empty() {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(gone, "the control client ends with the last watch");
        assert!(c.call(Call::Stop).ok);
        handle.join().unwrap();
        tmux(&["kill-server"]);
    }

    #[test]
    fn file_paths_stay_inside_the_worktree() {
        let env = env();
        let wt = env.root.join("wt");
        std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::write(wt.join("src/a.rs"), "x").unwrap();
        std::fs::write(env.root.join("outside"), "x").unwrap();
        std::os::unix::fs::symlink(env.root.join("outside"), wt.join("link")).unwrap();
        std::fs::create_dir_all(env.root.join("outside-dir")).unwrap();
        std::os::unix::fs::symlink(env.root.join("outside-dir"), wt.join("linkdir")).unwrap();
        std::os::unix::fs::symlink(env.root.join("missing"), wt.join("dangling")).unwrap();
        assert_eq!(file_in_worktree(&wt, "src/a.rs").unwrap(), "src/a.rs");
        assert!(file_in_worktree(&wt, "src/new.rs").is_ok());
        for bad in [
            "../outside",
            "src/../../outside",
            "/etc/passwd",
            "",
            "link",
            "linkdir/new.txt",
            "linkdir/sub/new.txt",
            "dangling",
        ] {
            assert!(file_in_worktree(&wt, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn editor_command_has_line_and_file() {
        assert_eq!(
            editor_argv(Some("code -w"), 12, "a.rs"),
            ["code", "-w", "+12", "a.rs"]
        );
        let v = editor_argv(None, 0, "a.rs");
        assert!(v[0] == "nvim" || v[0] == "vi");
        assert_eq!(&v[1..], ["+1", "a.rs"]);
        assert_eq!(editor_argv(Some("  "), 3, "b")[1..], ["+3", "b"]);
    }

    #[test]
    fn open_file_runs_the_editor_in_a_new_window() {
        if Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let mut env = env();
        let name = format!("slipway-open-{}", std::process::id());
        let tmux = |args: &[&str]| {
            let o = Command::new("tmux")
                .args(["-L", &name])
                .args(args)
                .env_remove("TMUX")
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        tmux(&["new-session", "-d", "-s", "t", "sleep 30"]);
        env.cfg.tmux_socket = Some(name.clone());
        let wt = env.root.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join("f.txt"), "x").unwrap();
        let editor = env.root.join("ed.sh");
        let out = env.root.join("args.txt");
        std::fs::write(
            &editor,
            format!(
                "#!/bin/sh\npwd > {o}\necho \"$@\" >> {o}\n",
                o = out.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&editor, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let shared = Shared::new(env.cfg.clone());
        let r = shared
            .open_file(wt.to_str().unwrap(), "f.txt", 7, None, editor.to_str())
            .unwrap();
        assert!(r["window"].as_str().unwrap().starts_with('@'));
        assert!(r["pane"].as_str().unwrap().starts_with('%'));
        let mut text = String::new();
        for _ in 0..100 {
            text = std::fs::read_to_string(&out).unwrap_or_default();
            if text.lines().count() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut lines = text.lines();
        assert_eq!(
            Path::new(lines.next().unwrap_or(""))
                .canonicalize()
                .unwrap(),
            wt.canonicalize().unwrap()
        );
        assert_eq!(lines.next(), Some("+7 f.txt"));
        assert!(
            shared
                .open_file(wt.to_str().unwrap(), "../x", 1, None, editor.to_str())
                .is_err()
        );
        tmux(&["kill-server"]);
    }

    #[test]
    fn cleanup_uses_canonical_paths_and_fresh_live_sessions() {
        let env = env();
        let _repo = repo(&env.root);
        let done = env.root.join("repo.done");
        let link = env.root.join("done-link");
        std::os::unix::fs::symlink(&done, &link).unwrap();
        let handle = start(&env.cfg);
        let mut c = Client::connect(&env.cfg.socket);
        let _ = c.snapshot();
        // A harness that starts after the last poll must block both plan and run.
        session(&env, "late", "working", &done, 1, "");
        let r = c.call(Call::CleanupPlan {
            session: None,
            worktree: Some(done.to_string_lossy().into()),
            repo: None,
        });
        let plan: model::CleanupPlan = serde_json::from_value(r.result.unwrap()).unwrap();
        assert!(!plan.items[0].removable, "{plan:?}");
        let r = c.call(Call::CleanupRun {
            session: None,
            worktrees: vec![done.to_string_lossy().into()],
            close_session: false,
        });
        let result = r.result.unwrap();
        assert_eq!(result["removed"], 0, "{result}");
        assert!(
            result["message"]
                .as_str()
                .unwrap()
                .contains("another session")
        );
        assert!(done.exists());

        // Trailing slash and symlink spellings still see the live session.
        for path in [
            format!("{}/", done.display()),
            link.to_string_lossy().into_owned(),
        ] {
            let r = c.call(Call::CleanupPlan {
                session: None,
                worktree: Some(path),
                repo: None,
            });
            let plan: model::CleanupPlan = serde_json::from_value(r.result.unwrap()).unwrap();
            assert!(!plan.items[0].removable, "{plan:?}");
            assert!(plan.items[0].reason.contains("another session"));
        }
        assert!(c.call(Call::Stop).ok);
        handle.join().unwrap();
    }

    #[test]
    fn cpu_time_parses() {
        assert_eq!(parse_cpu("0:01.50"), Some(1.5));
        assert_eq!(parse_cpu("1:02:03"), Some(3723.0));
        assert_eq!(parse_cpu("1-00:00:00"), Some(86400.0));
        assert_eq!(parse_cpu("x"), None);
    }
}
