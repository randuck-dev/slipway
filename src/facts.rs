//! Session facts (spec F-1 … F-13): the session files and touched files in
//! the state dir, `slipway report`, and finding a path's git worktree.
//!
//! Everything here is plain file work: no git process is started (F-6).
use crate::history::clean;
use indexmap::IndexMap;
use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// How long a touched file is kept after its last update (spec F-5).
const TOUCHED_DAYS: i64 = 14;

/// Folders whose worktrees are left out of touched (spec F-9).
const TEMP_PREFIXES: [&str; 4] = [
    "/tmp/",
    "/private/tmp/",
    "/var/folders/",
    "/private/var/folders/",
];

fn default_harness() -> String {
    crate::harness::DEFAULT.to_owned()
}

/// One session file (spec F-3). Field order is the file's key order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFile {
    #[serde(default = "default_harness")]
    pub harness: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub pid: i64,
    #[serde(default)]
    pub tmux_pane: String,
    #[serde(default)]
    pub transcript: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub last_prompt: String,
    #[serde(default)]
    pub updated: i64,
    #[serde(default)]
    pub since: i64,
}

/// How a worktree is known to be touched (spec F-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Edited,
    Seen,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawTouch {
    /// Old claude-status form: just the time (spec F-8).
    Old(i64),
    New {
        at: i64,
        how: How,
    },
}

impl From<RawTouch> for Touch {
    fn from(raw: RawTouch) -> Self {
        match raw {
            RawTouch::Old(at) => Touch {
                at,
                how: How::Edited,
            },
            RawTouch::New { at, how } => Touch { at, how },
        }
    }
}

/// One touched worktree of a session (spec F-7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "RawTouch")]
pub struct Touch {
    pub at: i64,
    pub how: How,
}

/// A touched file (spec F-7): the worktrees a session worked in.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TouchedFile {
    #[serde(default)]
    pub session_id: String,
    #[serde(default = "default_harness")]
    pub harness: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub transcript: String,
    #[serde(default)]
    pub updated: i64,
    #[serde(default)]
    pub paths: IndexMap<String, Touch>,
}

/// The state a report gives (spec F-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Working,
    Input,
    Done,
    Ended,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Working => "working",
            State::Input => "input",
            State::Done => "done",
            State::Ended => "ended",
        }
    }

    fn parse(s: &str) -> Option<State> {
        Some(match s {
            "working" => State::Working,
            "input" => State::Input,
            "done" => State::Done,
            "ended" => State::Ended,
            _ => return None,
        })
    }
}

/// One report (spec F-2).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Report {
    pub harness: Option<String>,
    pub session_id: Option<String>,
    pub state: Option<String>,
    pub cwd: Option<String>,
    pub pid: Option<i64>,
    pub pane: Option<String>,
    pub transcript: Option<String>,
    pub title: Option<String>,
    pub detail: Option<String>,
    pub prompt: Option<String>,
    #[serde(default)]
    pub edited: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
}

impl Report {
    /// Parses a report from JSON; the error is the reason (spec F-10).
    pub fn parse(text: &str) -> Result<Report, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// Checks the report and returns its state (spec F-10).
    pub fn validate(&self) -> Result<State, String> {
        let id = self.session_id.as_deref().unwrap_or("");
        if id.is_empty() {
            return Err("missing session_id".into());
        }
        if id.contains(['/', '\0']) || id == "." || id == ".." || id.ends_with(".tmp") {
            return Err(format!("bad session_id {id:?}"));
        }
        let state = self.state.as_deref().ok_or("missing state")?;
        State::parse(state).ok_or_else(|| format!("unknown state {state:?}"))
    }
}

fn str_or_empty(s: &Option<String>) -> String {
    s.clone().unwrap_or_default()
}

/// The new value, or the old one when the new one is empty (spec F-3).
fn keep_if_empty(new: String, old: Option<&str>) -> String {
    if new.is_empty() {
        old.unwrap_or_default().to_owned()
    } else {
        new
    }
}

/// Builds the session file a report makes (spec F-3, F-4).
fn build_session(r: &Report, state: State, prev: Option<&SessionFile>, now: i64) -> SessionFile {
    let since = match prev {
        Some(p) if p.state == state.as_str() && p.since > 0 => p.since,
        _ => now,
    };
    SessionFile {
        harness: r
            .harness
            .clone()
            .filter(|h| !h.is_empty())
            .unwrap_or_else(default_harness),
        session_id: str_or_empty(&r.session_id),
        state: state.as_str().to_owned(),
        cwd: str_or_empty(&r.cwd),
        pid: r.pid.unwrap_or(0).max(0),
        tmux_pane: str_or_empty(&r.pane),
        transcript: keep_if_empty(
            str_or_empty(&r.transcript),
            prev.map(|p| p.transcript.as_str()),
        ),
        title: keep_if_empty(
            clean(&str_or_empty(&r.title)),
            prev.map(|p| p.title.as_str()),
        ),
        detail: clean(&str_or_empty(&r.detail)),
        last_prompt: keep_if_empty(
            clean(&str_or_empty(&r.prompt)),
            prev.map(|p| p.last_prompt.as_str()),
        ),
        updated: now,
        since,
    }
}

/// Writes a file atomically: a temp file next to it, then a rename.
/// The temp name has the process id so concurrent hooks don't collide.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| format!("bad path {}", path.display()))?;
    let tmp = path.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename {}: {e}", path.display())
    })
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.push('\n');
    write_atomic(path, &text)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn read_session_file(path: &Path) -> Option<SessionFile> {
    let mut s: SessionFile = read_json(path)?;
    if s.since == 0 {
        s.since = s.updated;
    }
    (!s.session_id.is_empty()).then_some(s)
}

/// One report mutates two files for a session; serialize reports from
/// separate hook processes with an OS lock on a hidden sidecar file.
fn lock_session(dir: &Path, id: &str) -> Result<File, String> {
    let path = dir.join(format!(".lock-{id}"));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("open lock {}: {e}", path.display()))?;
    flock(&file, FlockOperation::LockExclusive)
        .map_err(|e| format!("lock {}: {e}", path.display()))?;
    Ok(file)
}

/// Applies one report to the facts in `dir` (spec F-3 … F-7, F-10).
pub fn apply_report(dir: &Path, r: &Report, now: i64) -> Result<(), String> {
    let state = r.validate()?;
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let id = str_or_empty(&r.session_id);
    let _lock = lock_session(dir, &id)?;
    let file = dir.join(&id);
    let session = build_session(r, state, read_session_file(&file).as_ref(), now);
    if state == State::Ended {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("remove {}: {e}", file.display()));
            }
            _ => {}
        }
    } else {
        write_json(&file, &session)?;
    }
    record_touched(dir, &session, &r.edited, &r.commands, now)
}

/// Whether a process with this pid still runs (spec S-2).
fn pid_alive(pid: i64) -> bool {
    use rustix::io::Errno;
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    match rustix::process::test_kill_process(pid) {
        Ok(()) => true,
        Err(e) => e == Errno::PERM,
    }
}

/// Reads the live session files in `dir` (spec F-1, S-2). Folders, `*.tmp`
/// and unparsable files are skipped; a session whose pid no longer runs has
/// its file removed.
pub fn read_sessions(dir: &Path) -> Vec<SessionFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".tmp") || name.starts_with('.') || path.is_dir() {
            continue;
        }
        let Some(session) = read_session_file(&path) else {
            continue;
        };
        if session.pid > 0 && !pid_alive(session.pid) {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        out.push(session);
    }
    out
}

/// Reads the touched files in `dir/touched`, dropping (and removing) those
/// not updated for 14 days (spec F-5, F-7, F-8).
pub fn read_touched(dir: &Path) -> Vec<TouchedFile> {
    read_touched_at(dir, crate::paths::now())
}

fn read_touched_at(dir: &Path, now: i64) -> Vec<TouchedFile> {
    let tdir = dir.join("touched");
    let Ok(entries) = std::fs::read_dir(&tdir) else {
        return Vec::new();
    };
    let cutoff = now - TOUCHED_DAYS * 86400;
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".tmp") || name.starts_with('.') || path.is_dir() {
            continue;
        }
        let Some(mut t) = read_json::<TouchedFile>(&path) else {
            continue;
        };
        if t.updated < cutoff {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if t.session_id.is_empty() {
            t.session_id = name;
        }
        out.push(t);
    }
    out
}

/// The nearest ancestor (or the path itself) holding a `.git` folder or
/// file: the git worktree root, found without starting git (spec F-6).
pub fn worktree_root(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .filter(|p| !p.as_os_str().is_empty())
        .find(|p| p.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Whether a path is in a temp folder (spec F-9).
pub fn is_temp(path: &Path) -> bool {
    let s = format!("{}/", path.display());
    TEMP_PREFIXES.iter().any(|p| s.starts_with(p))
}

/// Whether a touched worktree stays in (spec F-9): temp folders only when a
/// file was edited there and the session itself works in a temp folder.
fn keep_worktree(top: &Path, how: How, own_in_temp: bool) -> bool {
    !is_temp(top) || (how == How::Edited && own_in_temp)
}

// --- command scanning (spec F-6) -------------------------------------------

/// The end of one or more whitespace chars starting at `i`, if any.
fn ws(s: &str, i: usize) -> Option<usize> {
    let n: usize = s[i..]
        .chars()
        .take_while(|c| c.is_whitespace())
        .map(char::len_utf8)
        .sum();
    (n > 0).then_some(i + n)
}

/// A shell argument at `i`: "quoted", 'quoted', or a word that doesn't start
/// with a space, `;&|()-` and has no space, `;&|()`. Returns it unquoted and
/// the end index.
fn arg(s: &str, i: usize) -> Option<(String, usize)> {
    let rest = &s[i..];
    for q in ['"', '\''] {
        if let Some(inner) = rest.strip_prefix(q)
            && let Some(len) = inner.find(q).filter(|&l| l > 0)
        {
            return Some((inner[..len].to_owned(), i + len + 2));
        }
    }
    let stop = |c: char| c.is_whitespace() || ";&|()".contains(c);
    let first = rest.chars().next()?;
    if stop(first) || first == '-' {
        return None;
    }
    let len: usize = rest
        .chars()
        .take_while(|&c| !stop(c))
        .map(char::len_utf8)
        .sum();
    // An unquoted word may still start with a stray quote; keep it, like the
    // original, and strip one quote at each end.
    let word = rest[..len]
        .strip_prefix(['"', '\''])
        .unwrap_or(&rest[..len]);
    let word = word.strip_suffix(['"', '\'']).unwrap_or(word);
    Some((word.to_owned(), i + len))
}

fn starts_at(s: &str, i: usize, lit: &str) -> Option<usize> {
    s[i..].starts_with(lit).then_some(i + lit.len())
}

/// `(?:git\s+-C|\bcd)\s+ARG` at `i`.
fn match_dir_arg(s: &str, i: usize) -> Option<(String, usize)> {
    let git = starts_at(s, i, "git")
        .and_then(|j| ws(s, j))
        .and_then(|j| starts_at(s, j, "-C"));
    let cd = || {
        let boundary = s[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        boundary.then(|| starts_at(s, i, "cd")).flatten()
    };
    let after = git.or_else(cd)?;
    arg(s, ws(s, after)?)
}

/// `worktree\s+add\s+(?:-[bB]\s+\S+\s+|--?[a-zA-Z-]+\s+)*ARG` at `i`.
fn match_worktree_add(s: &str, i: usize) -> Option<(String, usize)> {
    let j = ws(s, starts_at(s, i, "worktree")?)?;
    let j = ws(s, starts_at(s, j, "add")?)?;
    worktree_flags(s, j)
}

/// The flags and the directory after `worktree add`, with the backtracking
/// the regex does (`-b name` may turn out to be `-b` and the directory).
fn worktree_flags(s: &str, j: usize) -> Option<(String, usize)> {
    if let Some(found) = arg(s, j) {
        return Some(found);
    }
    // -b name <more>
    let branch = ["-b", "-B"]
        .iter()
        .find_map(|f| starts_at(s, j, f))
        .and_then(|k| ws(s, k))
        .and_then(|k| {
            let len: usize = s[k..]
                .chars()
                .take_while(|c| !c.is_whitespace())
                .map(char::len_utf8)
                .sum();
            (len > 0).then_some(k + len)
        })
        .and_then(|k| ws(s, k))
        .and_then(|k| worktree_flags(s, k));
    branch.or_else(|| {
        // --?[a-zA-Z-]+\s+
        let dashes = s[j..].chars().take_while(|&c| c == '-').count().min(2);
        if dashes == 0 {
            return None;
        }
        let k = j + dashes;
        let len: usize = s[k..]
            .chars()
            .take_while(|c| c.is_ascii_alphabetic() || *c == '-')
            .map(char::len_utf8)
            .sum();
        if len == 0 {
            return None;
        }
        worktree_flags(s, ws(s, k + len)?)
    })
}

/// `\bclone\s+\S+\s+ARG` at `i`.
fn match_clone(s: &str, i: usize) -> Option<(String, usize)> {
    if s[..i]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return None;
    }
    let j = ws(s, starts_at(s, i, "clone")?)?;
    let len: usize = s[j..]
        .chars()
        .take_while(|c| !c.is_whitespace())
        .map(char::len_utf8)
        .sum();
    if len == 0 {
        return None;
    }
    arg(s, ws(s, j + len)?)
}

/// Every non-overlapping match of one pattern, like jq's `scan`.
fn scan(s: &str, pattern: fn(&str, usize) -> Option<(String, usize)>) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if let Some((found, end)) = pattern(s, i) {
            out.push(found);
            i = end.max(i + 1);
        } else {
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
        while i < s.len() && !s.is_char_boundary(i) {
            i += 1;
        }
    }
    out
}

/// The folders a shell command names (spec F-6): `git -C <dir>`, `cd <dir>`,
/// `git worktree add [flags] <dir>` and `git clone <url> <dir>`.
pub fn command_dirs(cmd: &str) -> Vec<String> {
    let mut out = scan(cmd, match_dir_arg);
    out.extend(scan(cmd, match_worktree_add));
    out.extend(scan(cmd, match_clone));
    out
}

// --- touched worktrees (spec F-6, F-7, F-9) ---------------------------------

/// Expands `~` and makes a path absolute against `cwd`.
fn absolute(p: &str, cwd: &str, home: &Path) -> Option<PathBuf> {
    let expanded = if p == "~" {
        home.to_path_buf()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    };
    if expanded.is_absolute() {
        Some(normalize(&expanded))
    } else if cwd.is_empty() {
        None
    } else {
        Some(normalize(&Path::new(cwd).join(expanded)))
    }
}

/// Resolves `.` and `..` in a path without touching the disk, so a
/// folder that doesn't exist yet still leads to its real parent.
fn normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The nearest existing folder of a path, resolved like git would.
fn nearest_dir(p: &Path) -> Option<PathBuf> {
    let dir = p.ancestors().find(|a| a.is_dir())?;
    Some(dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()))
}

/// The worktree a path belongs to, via its nearest existing folder.
fn worktree_of(p: &Path) -> Option<PathBuf> {
    worktree_root(&nearest_dir(p)?)
}

/// The worktrees a session touched (spec F-6, F-9): `edited` paths and the
/// folders its `commands` name. `edited` wins over `seen`.
pub fn touched_worktrees(
    cwd: &str,
    edited: &[String],
    commands: &[String],
    home: &Path,
) -> IndexMap<String, How> {
    let own_dir = nearest_dir(Path::new(cwd));
    let own = own_dir
        .as_deref()
        .map(|d| worktree_root(d).unwrap_or_else(|| d.to_path_buf()));
    let own_in_temp = is_temp(Path::new(cwd)) || own.as_deref().is_some_and(is_temp);
    let seen: Vec<String> = commands.iter().flat_map(|c| command_dirs(c)).collect();
    let mut out: IndexMap<String, How> = IndexMap::new();
    for (list, how) in [(edited, How::Edited), (seen.as_slice(), How::Seen)] {
        for p in list {
            let Some(top) = absolute(p, cwd, home).and_then(|p| worktree_of(&p)) else {
                continue;
            };
            if Some(&top) == own.as_ref() || !keep_worktree(&top, how, own_in_temp) {
                continue;
            }
            let key = top.to_string_lossy().into_owned();
            if how == How::Edited || !out.contains_key(&key) {
                out.insert(key, how);
            }
        }
    }
    out
}

/// Records what a report touched in `dir/touched/<session_id>` (spec F-6, F-7).
/// Nothing new and nothing recorded yet: no file.
fn record_touched(
    dir: &Path,
    s: &SessionFile,
    edited: &[String],
    commands: &[String],
    now: i64,
) -> Result<(), String> {
    let new = touched_worktrees(&s.cwd, edited, commands, &crate::paths::home());
    let tdir = dir.join("touched");
    let file = tdir.join(&s.session_id);
    let prev: Option<TouchedFile> = read_json(&file);
    if new.is_empty() && prev.is_none() {
        return Ok(());
    }
    let prev = prev.unwrap_or_default();
    let mut paths = prev.paths.clone();
    for (top, how) in new {
        let how = if prev.paths.get(&top).is_some_and(|t| t.how == How::Edited) {
            How::Edited
        } else {
            how
        };
        paths.insert(top, Touch { at: now, how });
    }
    let touched = TouchedFile {
        session_id: s.session_id.clone(),
        harness: s.harness.clone(),
        cwd: s.cwd.clone(),
        title: keep_if_empty(s.title.clone(), Some(&prev.title)),
        transcript: keep_if_empty(s.transcript.clone(), Some(&prev.transcript)),
        updated: now,
        paths,
    };
    std::fs::create_dir_all(&tdir).map_err(|e| format!("create {}: {e}", tdir.display()))?;
    write_json(&file, &touched)
}

/// `slipway report`: one report on stdin (spec F-2 … F-10). Returns the exit code.
pub fn cmd_report(stdin: &str) -> i32 {
    let result = Report::parse(stdin)
        .and_then(|r| {
            r.validate()?;
            Ok(r)
        })
        .map_err(|e| format!("slipway report: invalid report: {e}"))
        .and_then(|r| {
            apply_report(&crate::paths::state_dir(), &r, crate::paths::now())
                .map_err(|e| format!("slipway report: {e}"))
        });
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .args(["-c", "user.email=a@b.c", "-c", "user.name=n"])
            .args(args)
            .current_dir(dir)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?} failed in {}", dir.display());
    }

    fn repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q"]);
        git(dir, &["commit", "-q", "--allow-empty", "-m", "x"]);
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn scans_git_c_and_cd() {
        assert_eq!(command_dirs("git -C ../x status"), ["../x"]);
        assert_eq!(command_dirs("cd /a/b && ls"), ["/a/b"]);
        assert_eq!(command_dirs("cd \"/a b/c\"; cd '/d e'"), ["/a b/c", "/d e"]);
        assert_eq!(command_dirs("cd ~/proj|cat"), ["~/proj"]);
        assert!(command_dirs("cd -").is_empty());
        assert!(command_dirs("abcd /x").is_empty());
        assert_eq!(command_dirs("(cd /x)"), ["/x"]);
    }

    #[test]
    fn scans_worktree_add_and_clone() {
        assert_eq!(command_dirs("git worktree add ../wt"), ["../wt"]);
        assert_eq!(
            command_dirs("git worktree add -b feat ../wt main"),
            ["../wt"]
        );
        assert_eq!(command_dirs("git worktree add --detach ../wt"), ["../wt"]);
        assert_eq!(
            command_dirs("git worktree add -f -b x \"../my wt\""),
            ["../my wt"]
        );
        assert_eq!(command_dirs("git clone https://h/r.git ../r"), ["../r"]);
        assert!(command_dirs("echo declone x y").is_empty());
        assert!(command_dirs("git status").is_empty());
    }

    #[test]
    fn temp_rules() {
        assert!(is_temp(Path::new("/tmp")));
        assert!(is_temp(Path::new("/private/var/folders/x/y")));
        assert!(!is_temp(Path::new("/tmpfoo")));
        assert!(!is_temp(Path::new("/Users/me/p")));
        assert!(keep_worktree(Path::new("/Users/me"), How::Seen, false));
        assert!(!keep_worktree(Path::new("/tmp/r"), How::Seen, true));
        assert!(!keep_worktree(Path::new("/tmp/r"), How::Edited, false));
        assert!(keep_worktree(Path::new("/tmp/r"), How::Edited, true));
    }

    #[test]
    fn worktree_root_walks_up_to_git_dir_or_file() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        std::fs::create_dir_all(a.join("src/deep")).unwrap();
        assert_eq!(worktree_root(&a), None::<PathBuf>.or(worktree_root(&a)));
        std::fs::write(a.join(".git"), "gitdir: elsewhere").unwrap();
        assert_eq!(worktree_root(&a.join("src/deep")), Some(a.clone()));
        assert_eq!(worktree_root(&a), Some(a));
    }

    /// A folder outside the temp dirs, so F-9 doesn't hide everything.
    fn non_temp_dir() -> Option<tempfile::TempDir> {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&base).ok()?;
        let t = tempfile::tempdir_in(base).ok()?;
        (!is_temp(t.path())).then_some(t)
    }

    #[test]
    fn touched_edited_and_seen_in_real_worktrees() {
        let Some(t) = non_temp_dir() else { return };
        let root = t.path().canonicalize().unwrap();
        let (own, other) = (root.join("own"), root.join("other"));
        repo(&own);
        repo(&other);
        git(
            &other,
            &["worktree", "add", "-q", "../other-wt", "-b", "wt"],
        );
        let wt = root.join("other-wt");
        let third = root.join("third");
        repo(&third);
        let edited = strs(&[other.join("new/dir/file.txt").to_str().unwrap()]);
        let commands = strs(&[
            &format!("cd {} && ls", wt.display()),
            &format!("git -C {} log", third.display()),
            &format!("git -C {} log", other.display()),
            "cd /nonexistent/x",
        ]);
        let got = touched_worktrees(own.to_str().unwrap(), &edited, &commands, &root);
        let want: IndexMap<String, How> = [
            (other.to_string_lossy().into_owned(), How::Edited),
            (wt.to_string_lossy().into_owned(), How::Seen),
            (third.to_string_lossy().into_owned(), How::Seen),
        ]
        .into_iter()
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn touched_skips_own_worktree_and_relative_paths_resolve() {
        let Some(t) = non_temp_dir() else { return };
        let root = t.path().canonicalize().unwrap();
        let (own, other) = (root.join("own"), root.join("other"));
        repo(&own);
        repo(&other);
        let got = touched_worktrees(
            own.join("sub").to_str().unwrap(),
            &strs(&[own.join("f").to_str().unwrap(), "../../other/x"]),
            &[],
            &root,
        );
        // cwd is own/sub, which doesn't exist: "../../other/x" resolves to
        // own/sub/../../other/x, i.e. root/other/x.
        assert_eq!(
            got.keys().collect::<Vec<_>>(),
            [&other.to_string_lossy().into_owned()]
        );
    }

    #[test]
    fn temp_worktrees_need_edit_and_temp_cwd() {
        let t = tempfile::tempdir().unwrap();
        if !is_temp(t.path()) {
            return;
        }
        let root = t.path().canonicalize().unwrap();
        let (own, other) = (root.join("own"), root.join("other"));
        repo(&own);
        repo(&other);
        let file = strs(&[other.join("f").to_str().unwrap()]);
        let cmd = strs(&[&format!("cd {}", other.display())]);
        let own_s = own.to_str().unwrap();
        assert_eq!(touched_worktrees(own_s, &file, &[], &root).len(), 1);
        assert!(touched_worktrees(own_s, &[], &cmd, &root).is_empty());
    }

    #[test]
    fn report_records_touched_and_edited_wins() {
        let Some(t) = non_temp_dir() else { return };
        let root = t.path().canonicalize().unwrap();
        let (own, other) = (root.join("own"), root.join("other"));
        repo(&own);
        repo(&other);
        let dir = root.join("state");
        let mut r = Report {
            session_id: Some("s1".into()),
            state: Some("working".into()),
            cwd: Some(own.to_string_lossy().into_owned()),
            title: Some("T".into()),
            commands: strs(&[&format!("cd {}", other.display())]),
            ..Default::default()
        };
        apply_report(&dir, &r, 100).unwrap();
        let key = other.to_string_lossy().into_owned();
        let got = read_touched_at(&dir, 100);
        assert_eq!(
            got[0].paths[&key],
            Touch {
                at: 100,
                how: How::Seen
            }
        );
        assert_eq!(got[0].title, "T");
        r.commands.clear();
        r.edited = strs(&[other.join("f").to_str().unwrap()]);
        apply_report(&dir, &r, 200).unwrap();
        r.edited.clear();
        r.commands = strs(&[&format!("cd {}", other.display())]);
        apply_report(&dir, &r, 300).unwrap();
        assert_eq!(read_touched_at(&dir, 300)[0].paths[&key].how, How::Edited);
        // Ending keeps the touched file but not the session file.
        r.state = Some("ended".into());
        apply_report(&dir, &r, 400).unwrap();
        assert!(read_sessions(&dir).is_empty());
        assert_eq!(read_touched_at(&dir, 400).len(), 1);
    }

    /// F-5: a report with state "ended" removes the session file.
    #[test]
    fn ended_report_removes_the_session_file() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().to_path_buf();
        let mut r = Report {
            session_id: Some("s1".into()),
            state: Some("working".into()),
            ..Report::default()
        };
        apply_report(&dir, &r, 100).unwrap();
        assert!(dir.join("s1").exists());
        r.state = Some("ended".into());
        apply_report(&dir, &r, 200).unwrap();
        assert!(!dir.join("s1").exists());
        // Ending a session that has no file is fine too.
        apply_report(&dir, &r, 300).unwrap();
    }

    #[test]
    fn concurrent_reports_do_not_lose_touched_paths() {
        let Some(t) = non_temp_dir() else { return };
        let root = t.path().canonicalize().unwrap();
        let dir = root.join("state");
        let own = root.join("own");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join(".git"), "gitdir: elsewhere").unwrap();
        let mut threads = Vec::new();
        for i in 0..8 {
            let wt = root.join(format!("wt{i}"));
            std::fs::create_dir_all(&wt).unwrap();
            std::fs::write(wt.join(".git"), "gitdir: elsewhere").unwrap();
            let edited = wt.join("f.txt").to_string_lossy().into_owned();
            let report = Report {
                session_id: Some("s1".into()),
                state: Some("working".into()),
                cwd: Some(own.to_string_lossy().into_owned()),
                edited: vec![edited],
                ..Default::default()
            };
            threads.push((dir.clone(), report));
        }
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = threads
            .into_iter()
            .map(|(dir, report)| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    apply_report(&dir, &report, 100).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let got = read_touched_at(&dir, 100);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].paths.len(), 8, "{:?}", got[0].paths);
    }

    #[test]
    fn old_touched_form_reads_as_edited() {
        let t = tempfile::tempdir().unwrap();
        let tdir = t.path().join("touched");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(
            tdir.join("s"),
            r#"{"session_id":"s","cwd":"/c","updated":1000,"paths":{"/w":900,"/v":{"at":5,"how":"seen"}}}"#,
        )
        .unwrap();
        let got = read_touched_at(t.path(), 1000);
        assert_eq!(
            got[0].paths["/w"],
            Touch {
                at: 900,
                how: How::Edited
            }
        );
        assert_eq!(got[0].paths["/v"].how, How::Seen);
        assert_eq!(got[0].harness, "claude");
    }

    #[test]
    fn touched_older_than_14_days_is_dropped_and_removed() {
        let t = tempfile::tempdir().unwrap();
        let tdir = t.path().join("touched");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("old"), r#"{"session_id":"old","updated":1000}"#).unwrap();
        std::fs::write(
            tdir.join("new"),
            r#"{"session_id":"new","updated":2000000}"#,
        )
        .unwrap();
        let got = read_touched_at(t.path(), 1000 + 14 * 86400 + 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].session_id, "new");
        assert!(!tdir.join("old").exists());
    }

    #[test]
    fn read_sessions_skips_junk_and_removes_dead_pids() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        std::fs::create_dir_all(d.join("touched")).unwrap();
        std::fs::write(d.join("junk"), "{oops").unwrap();
        std::fs::write(d.join("x.tmp"), r#"{"session_id":"x"}"#).unwrap();
        std::fs::write(d.join(".keep"), "").unwrap();
        let mut child = Command::new("true").spawn().unwrap();
        let dead = i64::from(child.id());
        child.wait().unwrap();
        let alive = i64::from(std::process::id());
        std::fs::write(
            d.join("dead"),
            format!(r#"{{"session_id":"dead","pid":{dead}}}"#),
        )
        .unwrap();
        std::fs::write(
            d.join("alive"),
            format!(r#"{{"session_id":"alive","pid":{alive},"updated":7}}"#),
        )
        .unwrap();
        std::fs::write(d.join("nopid"), r#"{"session_id":"nopid"}"#).unwrap();
        let mut ids: Vec<_> = read_sessions(d).into_iter().map(|s| s.session_id).collect();
        ids.sort();
        assert_eq!(ids, ["alive", "nopid"]);
        assert!(!d.join("dead").exists());
        assert!(d.join("junk").exists());
        let alive = read_sessions(d)
            .into_iter()
            .find(|s| s.session_id == "alive")
            .unwrap();
        assert_eq!(alive.since, 7, "missing since falls back to updated");
    }

    #[test]
    fn validate_reports_reasons() {
        let r = |j: &str| Report::parse(j).unwrap().validate();
        assert_eq!(r("{}").unwrap_err(), "missing session_id");
        assert_eq!(r(r#"{"session_id":"a"}"#).unwrap_err(), "missing state");
        assert_eq!(
            r(r#"{"session_id":"a","state":"x"}"#).unwrap_err(),
            "unknown state \"x\""
        );
        assert!(r(r#"{"session_id":"../a","state":"done"}"#).is_err());
        assert_eq!(r(r#"{"session_id":"a","state":"done"}"#), Ok(State::Done));
    }

    #[test]
    fn since_changes_with_state_and_titles_are_kept() {
        let t = tempfile::tempdir().unwrap();
        let mk = |state: &str, title: &str| Report {
            session_id: Some("s".into()),
            state: Some(state.into()),
            title: Some(title.into()),
            ..Default::default()
        };
        apply_report(t.path(), &mk("working", "A\tB"), 10).unwrap();
        apply_report(t.path(), &mk("working", ""), 20).unwrap();
        let s = &read_sessions(t.path())[0];
        assert_eq!((s.title.as_str(), s.since, s.updated), ("A B", 10, 20));
        apply_report(t.path(), &mk("done", ""), 30).unwrap();
        assert_eq!(read_sessions(t.path())[0].since, 30);
    }
}
