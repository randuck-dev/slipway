//! Builds the `model::Snapshot` from facts, tmux/ps, git, gh and history
//! (spec S-3, T-1 … T-4, SB-*, ALL-*, P-1 … P-3). Used by the server.
//!
//! The `Collector` keeps what each source last said. `poll_light` refreshes the
//! cheap sources (facts, tmux, worktrees, changes); the slow ones (`gh`,
//! history) are split into plan, fetch (no lock held) and apply, so a slow
//! `gh` never delays the facts (P-1, A-5).
use crate::facts::{self, SessionFile, TouchedFile};
use crate::git;
use crate::harness::{self, Conversation as HistoryConv};
use crate::history;
use crate::model::{self, Snapshot, State};
use crate::notes::{self, Note};
use crate::proc::{RunError, RunOpts, Runner};
use crate::prs;
use crate::server::Config;
use crate::sessions;
use crate::store::{Names, Sections};
use crate::tmux::{self, Tmux, TmuxError};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Worktrees without a live session are re-checked at most this often (P-1).
const IDLE_RECHECK: Duration = Duration::from_secs(60);
/// Conversations shown per worktree in All sessions (ALL-5).
const PER_WORKTREE: usize = 10;
/// How often history is scanned while All sessions is open, and (for the
/// idle worktrees' "last chat") while it is closed.
pub const HISTORY_OPEN: Duration = Duration::from_secs(30);
pub const HISTORY_IDLE: Duration = Duration::from_secs(120);

/// Takes a lock even if another thread panicked while holding it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the server and the collector share.
pub struct Ctx {
    pub cfg: Config,
    pub runner: Runner,
    pub tmux: Tmux,
    pub sections: Mutex<Sections>,
    pub names: Mutex<Names>,
    /// Last known PRs per GitHub repo (kept when `gh` fails, T-4).
    pub prs: Mutex<HashMap<String, Vec<prs::Pr>>>,
    pub gh_missing: AtomicBool,
    messages: Mutex<Vec<String>>,
    /// Per stage: (runs, total ms), for `slipway stats` (P-4).
    timings: Mutex<BTreeMap<&'static str, (u64, u64)>>,
}

impl Ctx {
    pub fn new(cfg: Config) -> Ctx {
        let runner = Runner::new();
        let mut tmux = Tmux::new(runner.clone());
        if let Some(s) = &cfg.tmux_socket {
            tmux = tmux.with_socket(s);
        }
        let sections = crate::store::load_sections_from(&cfg.data_dir);
        let names = crate::store::load_names_from(&cfg.data_dir);
        Ctx {
            cfg,
            runner,
            tmux,
            sections: Mutex::new(sections),
            names: Mutex::new(names),
            prs: Mutex::new(HashMap::new()),
            gh_missing: AtomicBool::new(false),
            messages: Mutex::new(Vec::new()),
            timings: Mutex::new(BTreeMap::new()),
        }
    }

    /// Tells the user something once, however often it happens (P-5).
    pub fn message_once(&self, text: &str) {
        let mut m = lock(&self.messages);
        if !m.iter().any(|t| t == text) {
            m.push(text.to_string());
        }
    }

    fn messages(&self) -> Vec<String> {
        lock(&self.messages).clone()
    }

    /// Runs `f` and adds its time to `stage`.
    pub fn timed<T>(&self, stage: &'static str, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let out = f();
        let mut m = lock(&self.timings);
        let e = m.entry(stage).or_insert((0, 0));
        e.0 += 1;
        e.1 += t.elapsed().as_millis() as u64;
        out
    }

    /// (stage, runs, total ms) for `slipway stats`.
    pub fn stage_timings(&self) -> Vec<(&'static str, u64, u64)> {
        lock(&self.timings)
            .iter()
            .map(|(k, v)| (*k, v.0, v.1))
            .collect()
    }
}

/// What a poll should do (P-1 … P-3).
#[derive(Debug, Clone, Default)]
pub struct Due {
    /// tmux, ps, worktrees and changes (every 5 s while subscribed).
    pub live: bool,
    /// A refresh was asked for: look at everything now.
    pub force: bool,
    pub subscribed: bool,
    /// Rebuild the snapshot even if nothing changed (a store or notes change).
    pub rebuild: bool,
}

// ---- paths ---------------------------------------------------------------

/// The real path, else the path without a trailing slash.
pub fn canon(p: &str) -> String {
    std::fs::canonicalize(p)
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_else(|_| p.trim_end_matches('/').to_string())
}

/// Whether `path` is `root` or inside it.
pub fn is_within(path: &str, root: &str) -> bool {
    path == root || path.strip_prefix(root).is_some_and(|r| r.starts_with('/'))
}

pub fn base_name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string())
}

/// The main checkout of the repo `path` is in, read from disk, no process
/// (SB-11). A linked worktree's `.git` file points into
/// `<main>/.git/worktrees/<name>`.
pub fn repo_root_of(path: &Path) -> Option<PathBuf> {
    let wt = facts::worktree_root(path)?;
    let dot = wt.join(".git");
    if dot.is_dir() {
        return Some(wt);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let gitdir = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let gitdir = if Path::new(gitdir).is_absolute() {
        PathBuf::from(gitdir)
    } else {
        wt.join(gitdir)
    };
    let linked = gitdir
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n == "worktrees");
    if !linked {
        return Some(wt);
    }
    let common = gitdir.parent()?.parent()?;
    match common.file_name() {
        Some(n) if n == ".git" => common.parent().map(Path::to_path_buf),
        _ => Some(common.to_path_buf()),
    }
}

/// The group a session belongs to (SB-11, SB-14).
#[derive(Debug, Clone, PartialEq)]
struct RepoRef {
    name: String,
    root: Option<String>,
}

impl RepoRef {
    fn of(cwd: &str) -> RepoRef {
        let p = Path::new(cwd);
        if !p.is_dir() {
            return RepoRef {
                name: format!("{} (folder removed)", base_name(cwd)),
                root: None,
            };
        }
        match repo_root_of(p) {
            Some(root) => {
                let root = canon(&root.to_string_lossy());
                RepoRef {
                    name: base_name(&root),
                    root: Some(root),
                }
            }
            None => RepoRef {
                name: format!("{} (not a repo)", base_name(cwd)),
                root: None,
            },
        }
    }

    fn key(&self) -> String {
        self.root.clone().unwrap_or_else(|| self.name.clone())
    }
}

fn parse_state(s: &str) -> State {
    match s {
        "input" => State::Input,
        "working" => State::Working,
        _ => State::Done,
    }
}

/// Order of states (SB-13).
fn rank(s: State) -> u8 {
    match s {
        State::Input => 0,
        State::Done => 1,
        State::Working => 2,
        State::Untracked => 3,
    }
}

/// Harnesses whose executable is on the PATH (V2-23).
fn installed_harnesses() -> Vec<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    harness::all()
        .iter()
        .filter(|h| dirs.iter().any(|d| d.join(h.executable()).is_file()))
        .map(|h| h.name().to_string())
        .collect()
}

/// Notes by owner, read once per build.
#[derive(Default)]
struct NotesIndex(RefCell<HashMap<String, Vec<Note>>>);

impl NotesIndex {
    /// Pending notes of `owner`, on `worktree` only when given.
    fn count(&self, owner: &str, worktree: Option<&str>) -> usize {
        let mut m = self.0.borrow_mut();
        let all = m
            .entry(owner.to_string())
            .or_insert_with(|| notes::load(owner));
        all.iter()
            .filter(|n| worktree.is_none_or(|w| n.worktree == w))
            .count()
    }

    fn totals(&self) -> BTreeMap<String, usize> {
        self.0
            .borrow()
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.clone(), v.len()))
            .collect()
    }
}

// ---- the collector ---------------------------------------------------------

/// The diffstat of a worktree with changes: the earlier one while its key is
/// unchanged and it is younger than the idle re-check, else a fresh one (P-1).
fn stat_for(
    runner: &Runner,
    path: &str,
    key: &Option<String>,
    prior: Option<Change>,
) -> Option<git::DiffStat> {
    if let Some(c) = &prior
        && c.value
        && c.stat.is_some()
        && &c.key == key
        && c.at.elapsed() < IDLE_RECHECK
    {
        return c.stat;
    }
    git::worktree_diffstat(runner, Path::new(path))
}

#[derive(Debug, Clone)]
struct Change {
    key: Option<String>,
    at: Instant,
    value: bool,
    /// Lines added/removed against the review base; None while unknown (G-7).
    stat: Option<git::DiffStat>,
    /// Whether its work has landed (C-11), with what it was computed from.
    landed: Landed,
}

/// The branch's PR as far as the landed check needs it (C-11).
#[derive(Debug, Clone, Default)]
struct PrOf {
    repo: Option<String>,
    branch: Option<String>,
    kind: Option<String>,
}

/// A worktree's landed verdict (C-11), cached by change key and PR kind, so
/// it is recomputed when the worktree or its PR moves, else every minute (P-1).
#[derive(Debug, Clone)]
struct Landed {
    value: bool,
    key: Option<String>,
    pr_kind: Option<String>,
    at: Instant,
    /// Head commit of the merged PR, asked of `gh` once per PR.
    head_oid: Option<String>,
}

/// The landed verdict of one worktree, reusing `prior` while its inputs and
/// age allow it (C-11, P-1).
fn landed_of(
    runner: &Runner,
    path: &str,
    key: &Option<String>,
    pr: &PrOf,
    prior: Option<&Landed>,
) -> Landed {
    let same_pr = |p: &Landed| p.pr_kind == pr.kind;
    if let Some(p) = prior
        && p.key == *key
        && same_pr(p)
        && p.at.elapsed() < IDLE_RECHECK
    {
        return p.clone();
    }
    let head_oid = match (pr.kind.as_deref(), prior) {
        (Some("merged"), Some(p)) if same_pr(p) && p.head_oid.is_some() => p.head_oid.clone(),
        (Some("merged"), _) => pr
            .repo
            .as_deref()
            .zip(pr.branch.as_deref())
            .and_then(|(repo, branch)| git::merged_head(runner, repo, branch)),
        _ => None,
    };
    let info = pr.kind.as_deref().map(|k| git::PrInfo {
        state: git::pr_state(k).to_string(),
        head_oid: head_oid.clone(),
    });
    // `removable` of a landed check means "landed" (C-11).
    let value = git::landed_check(runner, Path::new(path), info.as_ref()).removable;
    Landed {
        value,
        key: key.clone(),
        pr_kind: pr.kind.clone(),
        at: Instant::now(),
        head_oid,
    }
}

/// What to check for one worktree: its path, current change key, the earlier
/// result (reused while the key and age allow it) and its PR.
struct Check {
    path: String,
    key: Option<String>,
    prior: Option<Change>,
    pr: PrOf,
}

/// The outcome of a `Check`.
struct Checked {
    path: String,
    key: Option<String>,
    value: bool,
    stat: Option<git::DiffStat>,
    landed: Landed,
}

/// A conversation with the worktree and repo it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvInfo {
    conv: HistoryConv,
    worktree: Option<String>,
    root: Option<String>,
}

/// Where sessions are: what to watch (P-1).
#[derive(Default)]
struct Places {
    /// Main checkouts of every repo with a session, pane or touched worktree.
    roots: BTreeSet<String>,
    /// Worktrees a live session works in or touched: checked every poll.
    live: BTreeSet<String>,
    /// Worktrees with an untracked pane.
    panes: BTreeSet<String>,
    /// Repos that have a session or pane (idle worktrees are looked for here).
    shown: BTreeSet<String>,
}

pub struct Collector {
    ctx: std::sync::Arc<Ctx>,
    facts_key: String,
    sessions: Vec<SessionFile>,
    touched: HashMap<String, TouchedFile>,
    panes: Vec<tmux::Pane>,
    panes_known: bool,
    harness_procs: Vec<tmux::HarnessProc>,
    background: Vec<tmux::Background>,
    bg_missing: bool,
    wts: HashMap<String, Vec<git::Worktree>>,
    github: HashMap<String, Option<String>>,
    changes: HashMap<String, Change>,
    history: Option<Vec<ConvInfo>>,
    last_chat: HashMap<String, (i64, String)>,
    installed: Vec<String>,
    note_totals: BTreeMap<String, usize>,
    idle_candidates: bool,
    snap: Snapshot,
}

impl Collector {
    pub fn new(ctx: std::sync::Arc<Ctx>) -> Collector {
        Collector {
            ctx,
            facts_key: String::new(),
            sessions: Vec::new(),
            touched: HashMap::new(),
            panes: Vec::new(),
            panes_known: false,
            harness_procs: Vec::new(),
            background: Vec::new(),
            bg_missing: false,
            wts: HashMap::new(),
            github: HashMap::new(),
            changes: HashMap::new(),
            history: None,
            last_chat: HashMap::new(),
            installed: installed_harnesses(),
            note_totals: BTreeMap::new(),
            idle_candidates: false,
            snap: Snapshot::default(),
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snap
    }

    /// Whether All sessions is open (ALL-2).
    pub fn all_open(&self) -> bool {
        self.is_open("all")
    }

    fn is_open(&self, key: &str) -> bool {
        lock(&self.ctx.sections).is_folded(&format!("open:{key}"))
    }

    /// How often history should be scanned now: while All sessions is open,
    /// else only for the idle worktrees' last chat; None: not at all.
    pub fn history_interval(&self) -> Option<Duration> {
        if self.all_open() {
            Some(HISTORY_OPEN)
        } else if self.idle_candidates {
            Some(HISTORY_IDLE)
        } else {
            None
        }
    }

    /// All sessions is open but nothing was scanned yet.
    pub fn history_missing(&self) -> bool {
        self.all_open() && self.history.is_none()
    }

    /// The cheap sources (P-1). Returns what changed when the snapshot was
    /// rebuilt, None when it was left alone.
    pub fn poll_light(&mut self, due: &Due) -> Option<Vec<String>> {
        let ctx = self.ctx.clone();
        let mut what: BTreeSet<String> = BTreeSet::new();
        let facts_changed = ctx.timed("facts", || self.read_facts(due.force));
        if facts_changed {
            what.insert("sessions".into());
        }
        if due.live || due.force || (facts_changed && due.subscribed) {
            if ctx.timed("tmux", || self.read_live()) {
                what.insert("sessions".into());
            }
            if ctx.timed("worktrees", || self.read_worktrees(due.force)) {
                what.insert("worktrees".into());
            }
        }
        if !(due.rebuild || due.force || !what.is_empty()) {
            return None;
        }
        what.extend(self.rebuild());
        Some(what.into_iter().collect())
    }

    // -- facts

    fn read_facts(&mut self, force: bool) -> bool {
        let dir = self.ctx.cfg.state_dir.clone();
        let key = facts_key(&dir);
        if !force && key == self.facts_key {
            return false;
        }
        self.facts_key = key;
        let sessions = sessions::live_sessions_in(&dir);
        let touched: HashMap<String, TouchedFile> = facts::read_touched(&dir)
            .into_iter()
            .map(|t| (t.session_id.clone(), t))
            .collect();
        let changed = sessions != self.sessions || touched != self.touched;
        self.sessions = sessions;
        self.touched = touched;
        changed
    }

    // -- tmux, ps, background sessions

    fn read_live(&mut self) -> bool {
        let before = (
            self.panes.clone(),
            self.harness_procs.clone(),
            self.background.clone(),
        );
        match self.ctx.tmux.list_panes() {
            Ok(p) => {
                self.panes = p;
                self.panes_known = true;
            }
            Err(TmuxError::Run(RunError::NotFound(_))) => {
                self.ctx
                    .message_once("tmux is not installed: panes and untracked sessions are off");
                self.panes.clear();
                self.panes_known = false;
            }
            Err(_) => {}
        }
        if let Ok(procs) = self.ctx.tmux.process_table() {
            self.harness_procs = tmux::find_harness_processes(&self.panes, &procs);
        }
        self.read_background();
        before
            != (
                self.panes.clone(),
                self.harness_procs.clone(),
                self.background.clone(),
            )
    }

    /// Asked only when a session has no pane (S-3).
    fn read_background(&mut self) {
        let needs = self.sessions.iter().any(|s| self.pane_of(s).is_none());
        if !needs || self.bg_missing {
            self.background.clear();
            return;
        }
        match self.ctx.tmux.background_sessions() {
            Ok(b) => self.background = b,
            Err(TmuxError::Run(RunError::NotFound(_))) => {
                self.bg_missing = true;
                self.ctx
                    .message_once("claude is not installed: background sessions are off");
            }
            Err(_) => {}
        }
    }

    /// The real pane a session reports, if tmux knows it (J-1, VW-9).
    fn pane_of(&self, s: &SessionFile) -> Option<String> {
        let p = &s.tmux_pane;
        if !tmux::is_pane_id(p) {
            return None;
        }
        let known = !self.panes_known || self.panes.iter().any(|x| &x.id == p);
        known.then(|| p.clone())
    }

    // -- worktrees and changes

    fn places(&self) -> Places {
        let mut pl = Places::default();
        for s in &self.sessions {
            let cwd = canon(&s.cwd);
            if let Some(wt) = facts::worktree_root(Path::new(&cwd)) {
                let wt = canon(&wt.to_string_lossy());
                if let Some(r) = repo_root_of(Path::new(&wt)) {
                    let r = canon(&r.to_string_lossy());
                    pl.shown.insert(r.clone());
                    pl.roots.insert(r);
                }
                pl.live.insert(wt);
            }
            for p in self
                .touched
                .get(&s.session_id)
                .iter()
                .flat_map(|t| t.paths.keys())
            {
                if !Path::new(p).is_dir() {
                    continue;
                }
                let p = canon(p);
                if let Some(r) = repo_root_of(Path::new(&p)) {
                    pl.roots.insert(canon(&r.to_string_lossy()));
                }
                pl.live.insert(p);
            }
        }
        for hp in &self.harness_procs {
            let Some(pane) = self.panes.iter().find(|p| p.id == hp.pane_id) else {
                continue;
            };
            let cwd = canon(&pane.cwd);
            if let Some(wt) = facts::worktree_root(Path::new(&cwd)) {
                pl.panes.insert(canon(&wt.to_string_lossy()));
            }
            if let Some(r) = repo_root_of(Path::new(&cwd)) {
                let r = canon(&r.to_string_lossy());
                pl.shown.insert(r.clone());
                pl.roots.insert(r);
            }
        }
        pl
    }

    /// Linked worktrees of `root` nothing runs in (SB-40, SB-43).
    fn idle_paths(&self, root: &str, pl: &Places) -> Vec<String> {
        let Some(list) = self.wts.get(root) else {
            return Vec::new();
        };
        list.iter()
            .skip(1)
            .filter(|w| !w.bare && Path::new(&w.path).is_dir())
            .map(|w| w.path.clone())
            .filter(|p| !pl.live.contains(p) && !pl.panes.contains(p))
            .collect()
    }

    fn read_worktrees(&mut self, force: bool) -> bool {
        let pl = self.places();
        let mut changed = self.read_worktree_lists(&pl);
        let live: Vec<String> = pl.live.iter().cloned().collect();
        let idle: Vec<String> = pl
            .shown
            .iter()
            .flat_map(|r| self.idle_paths(r, &pl))
            .collect();
        self.idle_candidates = !idle.is_empty();
        let mut todo: Vec<Check> = Vec::new();
        for p in &live {
            todo.push(self.check_of(p));
        }
        for p in &idle {
            let c = self.check_of(p);
            let fresh = self.changes.get(p).is_some_and(|old| {
                old.key == c.key
                    && old.at.elapsed() < IDLE_RECHECK
                    && old.landed.pr_kind == c.pr.kind
            });
            if force || !fresh {
                todo.push(c);
            }
        }
        for c in self.check_changes(todo) {
            let before = self
                .changes
                .get(&c.path)
                .map(|o| (o.value, o.stat, o.landed.value));
            let now = (c.value, c.stat, c.landed.value);
            changed |= before != Some(now) && (before.is_some() || c.value || c.landed.value);
            self.changes.insert(
                c.path,
                Change {
                    key: c.key,
                    at: Instant::now(),
                    value: c.value,
                    stat: c.stat,
                    landed: c.landed,
                },
            );
        }
        let keep: BTreeSet<&String> = live.iter().chain(idle.iter()).collect();
        self.changes.retain(|p, _| keep.contains(p));
        changed
    }

    /// What to check for `path`: its change key, earlier result and PR.
    fn check_of(&self, path: &str) -> Check {
        let root = repo_root_of(Path::new(path)).map(|r| canon(&r.to_string_lossy()));
        let branch = self.branch_in(root.as_deref(), path);
        let kind = self
            .pr_for(root.as_deref(), branch.as_deref())
            .map(|p| p.kind);
        let repo = root
            .as_deref()
            .and_then(|r| self.github.get(r))
            .cloned()
            .flatten();
        Check {
            path: path.to_string(),
            key: git::change_key(Path::new(path)),
            prior: self.changes.get(path).cloned(),
            pr: PrOf { repo, branch, kind },
        }
    }

    /// `git worktree list` per repo and its GitHub name, once (PR-4).
    fn read_worktree_lists(&mut self, pl: &Places) -> bool {
        let roots: Vec<String> = pl.roots.iter().cloned().collect();
        let runner = self.ctx.runner.clone();
        let lists: Vec<(String, Option<Vec<git::Worktree>>)> = std::thread::scope(|s| {
            let hs: Vec<_> = roots
                .iter()
                .map(|r| {
                    let runner = runner.clone();
                    s.spawn(move || (r.clone(), git::worktrees(&runner, Path::new(r)).ok()))
                })
                .collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut changed = false;
        for (root, list) in lists {
            if let Some(list) = list
                && self.wts.get(&root) != Some(&list)
            {
                self.wts.insert(root.clone(), list);
                changed = true;
            }
            self.github
                .entry(root.clone())
                .or_insert_with(|| git::github_repo(&runner, Path::new(&root)));
        }
        self.wts.retain(|r, _| pl.roots.contains(r));
        self.github.retain(|r, _| pl.roots.contains(r));
        changed
    }

    /// `git::has_changes` for each path, a few at a time (the runner caps
    /// them), and the diffstat of those with changes (G-7). The stat is
    /// recomputed only when the change key moved or the last one is older
    /// than the idle re-check, so untouched worktrees cost no extra git.
    fn check_changes(&self, todo: Vec<Check>) -> Vec<Checked> {
        let runner = self.ctx.runner.clone();
        std::thread::scope(|s| {
            let hs: Vec<_> = todo
                .into_iter()
                .map(|c| {
                    let runner = runner.clone();
                    s.spawn(move || {
                        let Check {
                            path,
                            key,
                            prior,
                            pr,
                        } = c;
                        let landed =
                            landed_of(&runner, &path, &key, &pr, prior.as_ref().map(|p| &p.landed));
                        let value = git::has_changes(&runner, Path::new(&path));
                        let stat = if value {
                            stat_for(&runner, &path, &key, prior)
                        } else {
                            None
                        };
                        Checked {
                            path,
                            key,
                            value,
                            stat,
                            landed,
                        }
                    })
                })
                .collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        })
    }

    // -- PRs (plan, fetch without the lock, apply)

    /// The GitHub repos to ask about (PR-3).
    pub fn prs_plan(&self) -> Vec<String> {
        if self.ctx.gh_missing.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let set: BTreeSet<String> = self.github.values().flatten().cloned().collect();
        set.into_iter().collect()
    }

    /// Stores what `gh` said; a failed call keeps the last known PRs (T-4).
    pub fn prs_apply(&mut self, fetched: Vec<(String, Option<Vec<prs::Pr>>)>) -> bool {
        let mut changed = false;
        let mut cache = lock(&self.ctx.prs);
        for (repo, list) in fetched {
            if let Some(list) = list
                && cache.get(&repo) != Some(&list)
            {
                cache.insert(repo, list);
                changed = true;
            }
        }
        changed
    }

    // -- history

    pub fn history_apply(&mut self, h: Vec<ConvInfo>) -> bool {
        let mut last: HashMap<String, (i64, String)> = HashMap::new();
        for c in &h {
            let Some(wt) = &c.worktree else { continue };
            let e = last.entry(wt.clone()).or_insert((0, String::new()));
            if c.conv.modified > e.0 {
                *e = (c.conv.modified, c.conv.harness.clone());
            }
        }
        self.last_chat = last;
        let changed = self.history.as_ref() != Some(&h);
        self.history = Some(h);
        changed
    }
}

/// A cheap fingerprint of the facts dir: names, sizes and mtimes (A-5).
fn facts_key(dir: &Path) -> String {
    let mut parts = Vec::new();
    for d in [dir.to_path_buf(), dir.join("touched")] {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                continue;
            }
            let t = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            parts.push(format!("{}:{}:{}", e.path().display(), t, m.len()));
        }
    }
    parts.sort();
    parts.join(";")
}

/// `gh pr list` per repo, in parallel under the runner's cap (PR-3, P-5).
pub fn prs_fetch(ctx: &Ctx, repos: &[String]) -> Vec<(String, Option<Vec<prs::Pr>>)> {
    ctx.timed("prs", || {
        std::thread::scope(|s| {
            let hs: Vec<_> = repos
                .iter()
                .map(|repo| s.spawn(move || (repo.clone(), fetch_prs_of(ctx, repo))))
                .collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        })
    })
}

fn fetch_prs_of(ctx: &Ctx, repo: &str) -> Option<Vec<prs::Pr>> {
    let mut argv = vec!["gh".to_string()];
    argv.extend(prs::gh_args());
    argv.extend(["-R".to_string(), repo.to_string()]);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    match ctx.runner.run(&argv, RunOpts::default()) {
        Ok(o) if o.ok() => prs::parse_prs(&o.stdout).ok(),
        Ok(_) => None,
        Err(RunError::NotFound(_)) => {
            ctx.gh_missing.store(true, Ordering::Relaxed);
            ctx.message_once("gh is not installed: PR and CI status are off");
            None
        }
        Err(_) => None,
    }
}

/// Every conversation of every harness, with its worktree and repo (ALL-1).
pub fn history_fetch(ctx: &Ctx) -> Vec<ConvInfo> {
    ctx.timed("history", || {
        let mut memo: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
        history::scan(&ctx.cfg.home, true, false)
            .into_iter()
            .map(|conv| {
                let (worktree, root) = memo
                    .entry(conv.cwd.clone())
                    .or_insert_with(|| places_of(&conv.cwd))
                    .clone();
                ConvInfo {
                    conv,
                    worktree,
                    root,
                }
            })
            .collect()
    })
}

/// The worktree and main checkout of a folder; None for folders that are
/// gone or outside git (ALL-4).
fn places_of(cwd: &str) -> (Option<String>, Option<String>) {
    let p = Path::new(cwd);
    if cwd.is_empty() || !p.is_dir() {
        return (None, None);
    }
    let Some(wt) = facts::worktree_root(p) else {
        return (None, None);
    };
    let wt = canon(&wt.to_string_lossy());
    let root = repo_root_of(Path::new(&wt)).map(|r| canon(&r.to_string_lossy()));
    (Some(wt), root)
}

// ---- the snapshot ----------------------------------------------------------

/// A session row with the group it belongs to and its own worktree.
struct Row {
    s: model::Session,
    repo: RepoRef,
    own: Option<String>,
}

impl Collector {
    /// Builds the snapshot from what the sources last said (T-1 … T-4).
    /// Returns "notes" when the pending notes changed.
    pub fn rebuild(&mut self) -> Vec<String> {
        let notes = NotesIndex::default();
        let pl = self.places();
        let mut rows = self.session_rows(&notes);
        rows.sort_by(|a, b| {
            let k = |r: &Row| {
                (
                    rank(r.s.state),
                    std::cmp::Reverse(r.s.since),
                    r.s.id.clone(),
                )
            };
            k(a).cmp(&k(b))
        });
        let taken: BTreeSet<String> = rows.iter().filter_map(|r| r.s.pane.clone()).collect();
        let untracked = self.untracked_rows(&taken);
        let sec = lock(&self.ctx.sections).clone();
        let sections = section_groups(&sec, &rows);
        let repos = self.repo_groups(&rows, &untracked, &sec, &pl, &notes);
        let all_sessions = self.all_sessions(&rows, &untracked, &sec);
        self.snap = Snapshot {
            generated: crate::paths::now(),
            default_harness: harness::DEFAULT.to_string(),
            installed: self.installed.clone(),
            sections,
            repos,
            all_sessions,
            all_sessions_folded: !sec.is_folded("open:all"),
            messages: self.ctx.messages(),
        };
        let totals = notes.totals();
        let mut extra = Vec::new();
        if totals != self.note_totals {
            extra.push("notes".to_string());
            self.note_totals = totals;
        }
        extra
    }

    fn session_rows(&self, notes: &NotesIndex) -> Vec<Row> {
        let names = lock(&self.ctx.names);
        let mut rows = Vec::new();
        for sf in &self.sessions {
            let pane = self.pane_of(sf);
            let bg = match pane {
                None => self
                    .background
                    .iter()
                    .find(|b| b.session_id == sf.session_id),
                Some(_) => None,
            };
            let cwd = canon(&sf.cwd);
            let own = own_worktree(&cwd);
            let repo = RepoRef::of(&cwd);
            let title = own
                .as_deref()
                .and_then(|o| names.get(o))
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .or_else(|| (!sf.title.is_empty()).then(|| sf.title.clone()))
                .unwrap_or_else(|| sf.session_id.clone());
            let s = model::Session {
                id: sf.session_id.clone(),
                harness: sf.harness.clone(),
                state: parse_state(bg.map_or(sf.state.as_str(), |b| b.state.as_str())),
                title,
                since: sf.since,
                cwd,
                pane,
                background: bg.is_some(),
                repo: Some(repo.name.clone()),
                worktrees: self.session_worktrees(sf, own.as_deref(), notes),
                expanded: self.is_open(&format!("session:{}", sf.session_id)),
                detail: sf.detail.clone(),
                last_prompt: sf.last_prompt.clone(),
                branch: own
                    .as_deref()
                    .and_then(|o| self.branch_in(repo.root.as_deref(), o)),
            };
            rows.push(Row { s, repo, own });
        }
        rows
    }

    /// Own worktree first, then touched ones with changes or notes (SB-30, SB-31).
    fn session_worktrees(
        &self,
        sf: &SessionFile,
        own: Option<&str>,
        notes: &NotesIndex,
    ) -> Vec<model::Worktree> {
        let id = &sf.session_id;
        let mut out = Vec::new();
        if let Some(own) = own {
            let w = self.worktree_row(own, model::How::Own, id, notes);
            if w.changes || w.notes > 0 || w.pr.is_some() {
                out.push(w);
            }
        }
        let Some(t) = self.touched.get(id) else {
            return out;
        };
        let mut seen = BTreeSet::new();
        for (p, touch) in &t.paths {
            if !Path::new(p).is_dir() {
                continue;
            }
            let p = canon(p);
            if Some(p.as_str()) == own || !seen.insert(p.clone()) {
                continue;
            }
            let how = match touch.how {
                facts::How::Edited => model::How::Edited,
                facts::How::Seen => model::How::Seen,
            };
            let w = self.worktree_row(&p, how, id, notes);
            if w.changes || w.notes > 0 {
                out.push(w);
            }
        }
        out
    }

    fn worktree_row(
        &self,
        path: &str,
        how: model::How,
        owner: &str,
        notes: &NotesIndex,
    ) -> model::Worktree {
        let root = repo_root_of(Path::new(path)).map(|r| canon(&r.to_string_lossy()));
        let branch = self.branch_in(root.as_deref(), path);
        let stat = self.changes.get(path).and_then(|c| c.stat);
        model::Worktree {
            path: path.to_string(),
            name: base_name(path),
            pr: self.pr_for(root.as_deref(), branch.as_deref()),
            branch,
            how,
            changes: self.changes.get(path).is_some_and(|c| c.value),
            notes: notes.count(owner, Some(path)),
            last_chat: None,
            last_harness: None,
            landed: self.changes.get(path).is_some_and(|c| c.landed.value),
            added: stat.map(|s| s.added),
            removed: stat.map(|s| s.removed),
        }
    }

    fn branch_in(&self, root: Option<&str>, path: &str) -> Option<String> {
        self.wts
            .get(root?)?
            .iter()
            .find(|w| w.path == path)?
            .branch
            .clone()
    }

    fn branch_of(&self, path: &str) -> Option<String> {
        let root = repo_root_of(Path::new(path)).map(|r| canon(&r.to_string_lossy()));
        self.branch_in(root.as_deref(), path)
    }

    /// The PR of a branch, matched by name (PR-3).
    fn pr_for(&self, root: Option<&str>, branch: Option<&str>) -> Option<model::Pr> {
        let repo = self.github.get(root?)?.as_ref()?;
        let cache = lock(&self.ctx.prs);
        let p = cache
            .get(repo)?
            .iter()
            .find(|p| Some(p.branch.as_str()) == branch)?;
        Some(model::Pr {
            number: p.number,
            url: p.url.clone(),
            kind: p.kind.clone(),
            ci: p.ci.clone(),
        })
    }

    /// Harness processes in panes no session reports (V2-19, SB-41).
    fn untracked_rows(&self, taken: &BTreeSet<String>) -> Vec<Row> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for hp in &self.harness_procs {
            if taken.contains(&hp.pane_id) || !seen.insert(hp.pane_id.clone()) {
                continue;
            }
            let Some(pane) = self.panes.iter().find(|p| p.id == hp.pane_id) else {
                continue;
            };
            let cwd = canon(&pane.cwd);
            let own = own_worktree(&cwd);
            let repo = RepoRef::of(&cwd);
            let title = own
                .as_deref()
                .and_then(|o| self.branch_of(o))
                .unwrap_or_else(|| base_name(&cwd));
            let s = model::Session {
                id: format!("pane:{}", pane.id),
                harness: hp.harness.to_string(),
                state: State::Untracked,
                title,
                since: 0,
                cwd,
                pane: Some(pane.id.clone()),
                background: false,
                repo: Some(repo.name.clone()),
                worktrees: Vec::new(),
                expanded: false,
                detail: String::new(),
                last_prompt: String::new(),
                branch: None,
            };
            out.push(Row { s, repo, own });
        }
        out.sort_by(|a, b| a.s.id.cmp(&b.s.id));
        out
    }

    /// Repo groups (SB-11, SB-15, SB-40 … SB-43).
    fn repo_groups(
        &self,
        rows: &[Row],
        untracked: &[Row],
        sec: &Sections,
        pl: &Places,
        notes: &NotesIndex,
    ) -> Vec<model::Repo> {
        let in_section: BTreeSet<&str> = sec
            .sections
            .iter()
            .flat_map(|s| s.sessions.iter().map(String::as_str))
            .collect();
        let mut groups = Groups::new(sec);
        for r in rows
            .iter()
            .filter(|r| !in_section.contains(r.s.id.as_str()))
        {
            groups.get(&r.repo).sessions.push(r.s.clone());
        }
        let mut rest: Vec<RepoRef> = rows
            .iter()
            .chain(untracked)
            .map(|r| r.repo.clone())
            .collect();
        rest.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.key().cmp(&b.key())));
        rest.dedup_by_key(|r| r.key());
        for repo in &rest {
            for u in untracked.iter().filter(|u| u.repo.key() == repo.key()) {
                groups.get(repo).untracked.push(u.s.clone());
            }
            let Some(root) = repo.root.as_deref().filter(|r| pl.shown.contains(*r)) else {
                continue;
            };
            let idle = self.idle_rows(root, pl, notes);
            if !idle.is_empty() {
                groups.get(repo).idle = idle;
            }
        }
        groups.finish()
    }

    /// Idle worktrees, most recent conversation first (SB-40, SB-42).
    fn idle_rows(&self, root: &str, pl: &Places, notes: &NotesIndex) -> Vec<model::Worktree> {
        let mut out: Vec<model::Worktree> = self
            .idle_paths(root, pl)
            .into_iter()
            .map(|p| {
                let mut w = self.worktree_row(&p, model::How::Own, &notes::idle_id(&p), notes);
                if let Some((t, h)) = self.last_chat.get(&p) {
                    w.last_chat = Some(*t);
                    w.last_harness = Some(h.clone());
                }
                w
            })
            .collect();
        out.sort_by(|a, b| {
            b.last_chat
                .cmp(&a.last_chat)
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    /// All sessions: repo → worktree → conversations (ALL-1 … ALL-5).
    fn all_sessions(
        &self,
        rows: &[Row],
        untracked: &[Row],
        sec: &Sections,
    ) -> Option<Vec<model::HistoryRepo>> {
        if !sec.is_folded("open:all") {
            return None;
        }
        let Some(hist) = &self.history else {
            return Some(Vec::new());
        };
        let live_wts: BTreeSet<&str> = rows
            .iter()
            .chain(untracked)
            .filter_map(|r| r.own.as_deref())
            .collect();
        let mut tree: BTreeMap<String, BTreeMap<String, Vec<model::Conversation>>> =
            BTreeMap::new();
        for ci in hist {
            let Some(wt) = &ci.worktree else { continue };
            if facts::is_temp(Path::new(wt)) && !live_wts.contains(wt.as_str()) {
                continue;
            }
            let root = ci.root.clone().unwrap_or_else(|| wt.clone());
            let live = rows
                .iter()
                .find(|r| ci.conv.id == r.s.id || ci.conv.id.ends_with(r.s.id.as_str()))
                .map(|r| r.s.state);
            tree.entry(root)
                .or_default()
                .entry(wt.clone())
                .or_default()
                .push(model::Conversation {
                    harness: ci.conv.harness.clone(),
                    id: ci.conv.id.clone(),
                    title: ci.conv.title.clone(),
                    modified: ci.conv.modified,
                    live,
                });
        }
        let mut repos: Vec<(i64, model::HistoryRepo)> = tree
            .into_iter()
            .map(|(root, wts)| self.history_repo(root, wts, untracked, &live_wts, sec))
            .collect();
        repos.sort_by(|a, b| {
            (b.1.live.cmp(&a.1.live))
                .then(b.0.cmp(&a.0))
                .then_with(|| a.1.name.cmp(&b.1.name))
        });
        Some(repos.into_iter().map(|(_, r)| r).collect())
    }

    fn history_repo(
        &self,
        root: String,
        wts: BTreeMap<String, Vec<model::Conversation>>,
        untracked: &[Row],
        live_wts: &BTreeSet<&str>,
        sec: &Sections,
    ) -> (i64, model::HistoryRepo) {
        let mut items: Vec<(i64, model::HistoryWorktree)> = Vec::new();
        for (path, mut convs) in wts {
            convs.sort_by_key(|c| std::cmp::Reverse(c.modified));
            mark_untracked(&mut convs, untracked, &path);
            let latest = convs.first().map_or(0, |c| c.modified);
            let live = live_wts.contains(path.as_str()) || convs.iter().any(|c| c.live.is_some());
            let older = convs.len().saturating_sub(PER_WORKTREE);
            convs.truncate(PER_WORKTREE);
            let folded = !sec.is_folded(&format!("open:all:{root}:{path}"));
            items.push((
                latest,
                model::HistoryWorktree {
                    name: base_name(&path),
                    path,
                    live,
                    folded,
                    conversations: convs,
                    older,
                },
            ));
        }
        items.sort_by_key(|i| std::cmp::Reverse((i.1.live, i.0)));
        let latest = items.iter().map(|i| i.0).max().unwrap_or(0);
        let live = items.iter().any(|i| i.1.live);
        let repo = model::HistoryRepo {
            name: base_name(&root),
            folded: !sec.is_folded(&format!("open:all:{root}")),
            root,
            live,
            worktrees: items.into_iter().map(|i| i.1).collect(),
        };
        (latest, repo)
    }
}

/// The worktree a folder is in (SB-31): its root, as a real path.
fn own_worktree(cwd: &str) -> Option<String> {
    facts::worktree_root(Path::new(cwd)).map(|p| canon(&p.to_string_lossy()))
}

/// An untracked pane's conversation is its worktree's newest one of that harness (ALL-3).
fn mark_untracked(convs: &mut [model::Conversation], untracked: &[Row], path: &str) {
    for u in untracked.iter().filter(|u| u.own.as_deref() == Some(path)) {
        if let Some(c) = convs
            .iter_mut()
            .find(|c| c.live.is_none() && c.harness == u.s.harness)
        {
            c.live = Some(State::Untracked);
        }
    }
}

/// The user's sections in their order, also empty ones (SB-10).
fn section_groups(sec: &Sections, rows: &[Row]) -> Vec<model::Section> {
    sec.sections
        .iter()
        .map(|s| model::Section {
            name: s.name.clone(),
            folded: sec.is_folded(&format!("section:{}", s.name)),
            sessions: rows
                .iter()
                .filter(|r| s.sessions.contains(&r.s.id))
                .map(|r| r.s.clone())
                .collect(),
        })
        .collect()
}

/// Repo groups in the order of their first session, then by name (SB-11).
struct Groups<'a> {
    sec: &'a Sections,
    order: Vec<String>,
    map: HashMap<String, model::Repo>,
}

impl<'a> Groups<'a> {
    fn new(sec: &'a Sections) -> Self {
        Groups {
            sec,
            order: Vec::new(),
            map: HashMap::new(),
        }
    }

    fn get(&mut self, r: &RepoRef) -> &mut model::Repo {
        let key = r.key();
        let (sec, order) = (self.sec, &mut self.order);
        self.map.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            model::Repo {
                name: r.name.clone(),
                root: r.root.clone(),
                folded: sec.is_folded(&format!("repo:{key}")),
                sessions: Vec::new(),
                untracked: Vec::new(),
                idle: Vec::new(),
            }
        })
    }

    fn finish(mut self) -> Vec<model::Repo> {
        let order = std::mem::take(&mut self.order);
        order
            .into_iter()
            .filter_map(|k| self.map.remove(&k))
            .filter(|r| !(r.sessions.is_empty() && r.untracked.is_empty() && r.idle.is_empty()))
            .collect()
    }
}
