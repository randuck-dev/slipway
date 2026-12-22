//! Git facts (spec SB-30 … SB-33, R-1, C-1 … C-4): worktrees, changes,
//! targets and merge bases, cleanup plans and runs. Uses proc.
use crate::proc::{Output, RunError, RunOpts, Runner};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The empty tree: what to compare with when there is nothing to compare
/// with (R-1, RV-2).
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Debug, Clone, PartialEq)]
pub enum GitError {
    Run(RunError),
    /// git ran and said no.
    Failed(String),
}

impl From<RunError> for GitError {
    fn from(e: RunError) -> Self {
        GitError::Run(e)
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::Run(e) => write!(f, "{e}"),
            GitError::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for GitError {}

/// One entry of `git worktree list`.
#[derive(Debug, Clone, PartialEq)]
pub struct Worktree {
    pub path: String,
    /// Short branch name; None when detached or bare.
    pub branch: Option<String>,
    pub bare: bool,
}

/// What GitHub says about a branch's PR, as far as cleanup needs it (C-2).
#[derive(Debug, Clone, PartialEq)]
pub struct PrInfo {
    /// `MERGED`, `OPEN`, `CLOSED` (as `gh` prints them; case is ignored).
    pub state: String,
    /// The PR's head commit, if known.
    pub head_oid: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub removable: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoveOutcome {
    pub removed: bool,
    pub branch_deleted: bool,
    /// Why the branch was kept, if it was (C-3).
    pub note: Option<String>,
}

/// What a review compares with (R-1).
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewBase {
    pub base: String,
    /// The target ref, or "(new repo)" when there is nothing to compare with.
    pub target: String,
}

fn opts(dir: &Path) -> RunOpts {
    RunOpts {
        cwd: Some(dir.to_path_buf()),
        ..RunOpts::default()
    }
}

fn git(r: &Runner, dir: &Path, args: &[&str]) -> Result<Output, GitError> {
    let mut argv = vec!["git"];
    argv.extend_from_slice(args);
    Ok(r.run(&argv, opts(dir))?)
}

/// Trimmed stdout of a git call that succeeded; None when git said no.
/// Only a missing git or an unusable directory is an error.
fn git_out(r: &Runner, dir: &Path, args: &[&str]) -> Result<Option<String>, GitError> {
    let o = git(r, dir, args)?;
    Ok(o.ok().then(|| o.stdout.trim().to_string()))
}

fn git_ok(r: &Runner, dir: &Path, args: &[&str]) -> bool {
    git(r, dir, args).map(|o| o.ok()).unwrap_or(false)
}

/// Parses `git worktree list --porcelain` (main checkout first).
pub fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut wt: Option<Worktree> = None;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                wt = Some(Worktree {
                    path: p.to_string(),
                    branch: None,
                    bare: false,
                });
            } else if let Some(w) = wt.as_mut() {
                if let Some(b) = line.strip_prefix("branch ") {
                    w.branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
                } else if line == "bare" {
                    w.bare = true;
                }
            }
        }
        out.extend(wt);
    }
    out
}

/// The worktrees of the repo `dir` is in, main checkout first (SB-30).
pub fn worktrees(r: &Runner, dir: &Path) -> Result<Vec<Worktree>, GitError> {
    let o = git(r, dir, &["worktree", "list", "--porcelain"])?;
    if !o.ok() {
        return Err(GitError::Failed(o.stderr.trim().to_string()));
    }
    Ok(parse_worktrees(&o.stdout))
}

/// The main checkout of the repo `dir` is in; None if it isn't in one.
#[cfg(test)]
pub fn main_checkout(r: &Runner, dir: &Path) -> Option<String> {
    worktrees(r, dir).ok()?.into_iter().next().map(|w| w.path)
}

/// The branch a worktree is compared with (R-1): origin/HEAD, else
/// origin/main, origin/master, main, master.
pub fn target_branch(r: &Runner, dir: &Path) -> Option<String> {
    let head = git_out(
        r,
        dir,
        &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"],
    );
    if let Ok(Some(t)) = head
        && !t.is_empty()
        && git_ok(
            r,
            dir,
            &["rev-parse", "--verify", "-q", &format!("{t}^{{commit}}")],
        )
    {
        return Some(t);
    }
    ["origin/main", "origin/master", "main", "master"]
        .into_iter()
        .find(|c| {
            git_ok(
                r,
                dir,
                &["rev-parse", "--verify", "-q", &format!("{c}^{{commit}}")],
            )
        })
        .map(str::to_string)
}

fn has_commits(r: &Runner, dir: &Path) -> bool {
    git_ok(r, dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])
}

fn new_repo() -> ReviewBase {
    ReviewBase {
        base: EMPTY_TREE.into(),
        target: "(new repo)".into(),
    }
}

/// What to review `dir` against (R-1, RV-2, R-11): its merge base with the
/// target; the empty tree when there are no commits, no target or no common
/// history. With no remote and the target being the branch you are on, only
/// uncommitted work counts, so the base is HEAD itself.
pub fn review_base(r: &Runner, dir: &Path) -> Result<ReviewBase, GitError> {
    if !git_ok(r, dir, &["rev-parse", "--git-dir"]) {
        return Err(GitError::Failed(format!(
            "not a git repo: {}",
            dir.display()
        )));
    }
    if !has_commits(r, dir) {
        return Ok(new_repo());
    }
    let Some(target) = target_branch(r, dir) else {
        return Ok(new_repo());
    };
    let no_remote = git_out(r, dir, &["remote"])?.unwrap_or_default().is_empty();
    let branch = git_out(r, dir, &["symbolic-ref", "--short", "-q", "HEAD"])?;
    if no_remote && branch.as_deref() == Some(target.as_str()) {
        let head = git_out(r, dir, &["rev-parse", "HEAD"])?.unwrap_or_default();
        return Ok(ReviewBase { base: head, target });
    }
    match git_out(r, dir, &["merge-base", "HEAD", &target])? {
        Some(base) if !base.is_empty() => Ok(ReviewBase { base, target }),
        _ => Ok(new_repo()),
    }
}

/// Whether there is anything to review in `dir` (SB-32): uncommitted or
/// untracked files, or commits that are not in the target. Against the
/// empty tree (no target) any commit counts; a main checkout without a
/// remote compares with HEAD, so only uncommitted work counts (R-11). Not a
/// repo: false.
pub fn has_changes(r: &Runner, dir: &Path) -> bool {
    let Ok(Some(status)) = git_out(r, dir, &["status", "--porcelain"]) else {
        return false;
    };
    if !status.is_empty() {
        return true;
    }
    if !has_commits(r, dir) {
        return false;
    }
    let Ok(b) = review_base(r, dir) else {
        return false;
    };
    if b.base == EMPTY_TREE {
        return true;
    }
    let range = format!("{}..HEAD", b.target);
    git_out(r, dir, &["rev-list", "--count", &range])
        .ok()
        .flatten()
        .and_then(|n| n.parse::<u64>().ok())
        .is_some_and(|n| n > 0)
}

/// The git dir of a checkout, read from disk: `.git` is a folder (main
/// checkout) or a file `gitdir: <path>` (linked worktree).
fn git_dir_of(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = fs::read_to_string(&dot).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let p = Path::new(target);
    Some(if p.is_absolute() {
        p.to_path_buf()
    } else {
        dir.join(p)
    })
}

fn mtime_nanos(p: &Path) -> u128 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// A cheap key that changes when a worktree's index or HEAD changes (P-1):
/// the index's mtime, HEAD's contents, and the branch's ref file mtime
/// (a commit moves the ref, not HEAD). No process is started. Untracked
/// file changes do not show here; the periodic recheck covers them.
pub fn change_key(dir: &Path) -> Option<String> {
    let gitdir = git_dir_of(dir)?;
    let head = fs::read_to_string(gitdir.join("HEAD")).ok()?;
    let common = fs::read_to_string(gitdir.join("commondir"))
        .ok()
        .map(|c| gitdir.join(c.trim()))
        .unwrap_or_else(|| gitdir.clone());
    let ref_time = head
        .trim()
        .strip_prefix("ref: ")
        .map_or(0, |r| mtime_nanos(&common.join(r)));
    Some(format!(
        "{}|{}|{}",
        mtime_nanos(&gitdir.join("index")),
        head.trim(),
        ref_time
    ))
}

/// The text of the review (R-1): `git diff <base>` (committed and
/// uncommitted) plus untracked files as additions. Does not touch the index.
pub fn review_diff(r: &Runner, dir: &Path, base: &str) -> Result<String, GitError> {
    let o = git(r, dir, &["diff", "--no-color", "--no-ext-diff", base])?;
    if !o.ok() {
        return Err(GitError::Failed(o.stderr.trim().to_string()));
    }
    let mut text = o.stdout;
    let list = git(
        r,
        dir,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?;
    for file in list.stdout.split('\0').filter(|f| !f.is_empty()) {
        let args = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-index",
            "--",
            "/dev/null",
            file,
        ];
        // Exit 1 means "they differ", which is what we want.
        let d = git(r, dir, &args)?;
        if d.code <= 1 {
            text.push_str(&d.stdout);
        }
    }
    Ok(text)
}

/// Lines added and removed in a review (G-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffStat {
    pub added: u32,
    pub removed: u32,
}

/// Sums `git diff --numstat` output; binary files ("-") count nothing.
fn parse_numstat(text: &str) -> DiffStat {
    let (mut added, mut removed) = (0u32, 0u32);
    for line in text.lines() {
        let mut cols = line.split('\t');
        let a = cols.next().and_then(|n| n.parse::<u32>().ok());
        let r = cols.next().and_then(|n| n.parse::<u32>().ok());
        added = added.saturating_add(a.unwrap_or(0));
        removed = removed.saturating_add(r.unwrap_or(0));
    }
    DiffStat { added, removed }
}

/// Lines of an untracked file as git counts them; binary (a NUL early on),
/// unreadable and huge files count nothing.
fn count_lines(path: &Path) -> u32 {
    const MAX: u64 = 8 * 1024 * 1024;
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 1;
    }
    if !meta.is_file() || meta.len() > MAX {
        return 0;
    }
    let Ok(bytes) = fs::read(path) else {
        return 0;
    };
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return 0;
    }
    let newlines = bytes.iter().filter(|b| **b == b'\n').count();
    let open_line = usize::from(bytes.last().is_some_and(|b| *b != b'\n'));
    u32::try_from(newlines + open_line).unwrap_or(u32::MAX)
}

/// Lines added and removed in `dir` against `base` (G-7): `git diff
/// --numstat <base>` (committed and uncommitted) plus every untracked file
/// as added, like the review shows. Does not touch the index.
pub fn diffstat(r: &Runner, dir: &Path, base: &str) -> Result<DiffStat, GitError> {
    let o = git(r, dir, &["diff", "--numstat", "--no-ext-diff", base])?;
    if !o.ok() {
        return Err(GitError::Failed(o.stderr.trim().to_string()));
    }
    let mut stat = parse_numstat(&o.stdout);
    let list = git(
        r,
        dir,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?;
    for file in list.stdout.split('\0').filter(|f| !f.is_empty()) {
        stat.added = stat.added.saturating_add(count_lines(&dir.join(file)));
    }
    Ok(stat)
}

/// `diffstat` against the worktree's own review base.
pub fn worktree_diffstat(r: &Runner, dir: &Path) -> Option<DiffStat> {
    let base = review_base(r, dir).ok()?;
    diffstat(r, dir, &base.base).ok()
}

/// `owner/name` of a GitHub remote URL (ssh or https); None for others (PR-4).
pub fn owner_repo(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (owner, tail) = rest.split_once('/')?;
    if tail.contains('/') {
        return None;
    }
    let name = tail.strip_suffix(".git").unwrap_or(tail);
    let name_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
    (!owner.is_empty()
        && owner.chars().all(name_char)
        && !name.is_empty()
        && name.chars().all(name_char))
    .then(|| format!("{owner}/{name}"))
}

/// The GitHub repo of `origin` (PR-4).
pub fn github_repo(r: &Runner, dir: &Path) -> Option<String> {
    let url = git_out(r, dir, &["remote", "get-url", "origin"]).ok()??;
    owner_repo(&url)
}

fn keep(reason: impl Into<String>) -> Verdict {
    Verdict {
        removable: false,
        reason: reason.into(),
    }
}

fn remove_ok(reason: impl Into<String>) -> Verdict {
    Verdict {
        removable: true,
        reason: reason.into(),
    }
}

/// Everything on the branch is part of the merged PR, or says why not (C-2).
fn all_in_pr(r: &Runner, dir: &Path, head_oid: Option<&str>) -> Result<(), &'static str> {
    const CANT_TELL: &str = "can't tell if all commits are in it";
    let Some(oid) = head_oid.filter(|o| !o.is_empty()) else {
        return Err(CANT_TELL);
    };
    if git_ok(r, dir, &["cat-file", "-e", &format!("{oid}^{{commit}}")]) {
        return if git_ok(r, dir, &["merge-base", "--is-ancestor", "HEAD", oid]) {
            Ok(())
        } else {
            Err("has commits not in it")
        };
    }
    // The PR got commits we never fetched: fine if all of ours were pushed.
    if git_ok(
        r,
        dir,
        &["merge-base", "--is-ancestor", "HEAD", "@{upstream}"],
    ) {
        Ok(())
    } else {
        Err(CANT_TELL)
    }
}

/// The checks every cleanup shares: a linked worktree on a branch (C-2).
/// None when it is one; else the reason it is not. `other_live_sessions_in_it`
/// is only asked for by removability, not by landing (C-11).
fn linked_branch_check(
    r: &Runner,
    worktree: &Path,
    other_live_sessions_in_it: bool,
) -> Option<Verdict> {
    if !worktree.is_dir() {
        return Some(keep("no longer exists"));
    }
    let git_dir = git_out(r, worktree, &["rev-parse", "--absolute-git-dir"]);
    let common = git_out(
        r,
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    let (Ok(Some(git_dir)), Ok(Some(common))) = (git_dir, common) else {
        return Some(keep("not a git repository"));
    };
    if git_dir == common {
        return Some(keep("main checkout, not a worktree"));
    }
    if other_live_sessions_in_it {
        return Some(keep("another session is running in it"));
    }
    let branch = git_out(r, worktree, &["symbolic-ref", "--short", "-q", "HEAD"]);
    if !matches!(branch, Ok(Some(b)) if !b.is_empty()) {
        return Some(keep("detached HEAD"));
    }
    None
}

/// Whether the work is in the target: its PR merged with all its commits, or
/// its branch contained in the target; else why not (C-2, C-11).
fn landed_reason(r: &Runner, worktree: &Path, pr: Option<&PrInfo>) -> Result<String, String> {
    let state = pr.map(|p| p.state.to_ascii_uppercase());
    let mut not_in_pr = None;
    if let (Some(pr), Some("MERGED")) = (pr, state.as_deref()) {
        match all_in_pr(r, worktree, pr.head_oid.as_deref()) {
            Ok(()) => return Ok("PR merged".into()),
            Err(why) => not_in_pr = Some(format!("PR merged, but {why}")),
        }
    }
    if state.as_deref() == Some("OPEN") {
        return Err("PR still open".into());
    }
    let Some(target) = target_branch(r, worktree) else {
        return Err(not_in_pr.unwrap_or_else(|| "no target branch to compare with".into()));
    };
    if git_ok(
        r,
        worktree,
        &["merge-base", "--is-ancestor", "HEAD", &target],
    ) {
        Ok(format!("merged into {target}"))
    } else {
        Err(not_in_pr.unwrap_or_else(|| format!("has commits not in {target}")))
    }
}

/// Whether a worktree's work has landed (C-11): a linked worktree on a
/// branch whose PR is merged with all its commits, or which the target
/// contains. Says nothing about whether it can be removed (see
/// `cleanup_check`): dirty or in use still counts as landed.
pub fn landed_check(r: &Runner, worktree: &Path, pr: Option<&PrInfo>) -> Verdict {
    if let Some(v) = linked_branch_check(r, worktree, false) {
        return v;
    }
    match landed_reason(r, worktree, pr) {
        // A branch the target "contains" only because nothing was ever
        // committed on it is new, not landed (C-11).
        Ok(why) if why.starts_with("merged into") && never_committed(r, worktree) => {
            keep("nothing committed on it yet")
        }
        Ok(why) => remove_ok(why),
        Err(why) => keep(why),
    }
}

/// True when the branch's reflog shows only its creation: nothing was
/// committed, merged, rebased or pulled onto it. No reflog: false.
fn never_committed(r: &Runner, worktree: &Path) -> bool {
    let Ok(Some(branch)) = git_out(r, worktree, &["symbolic-ref", "--short", "-q", "HEAD"]) else {
        return false;
    };
    let reflog = format!("refs/heads/{branch}");
    let Ok(Some(log)) = git_out(r, worktree, &["reflog", "show", "--format=%gs", &reflog]) else {
        return false;
    };
    let mut entries = log.lines().filter(|l| !l.trim().is_empty()).peekable();
    entries.peek().is_some() && entries.all(|e| e.starts_with("branch: Created"))
}

/// Whether a worktree can go (C-2, CL-9). Conservative: anything unclear
/// keeps it. `other_live_sessions_in_it`: another live session runs in it.
pub fn cleanup_check(
    r: &Runner,
    worktree: &Path,
    pr: Option<&PrInfo>,
    other_live_sessions_in_it: bool,
) -> Verdict {
    if let Some(v) = linked_branch_check(r, worktree, other_live_sessions_in_it) {
        return v;
    }
    match git_out(r, worktree, &["status", "--porcelain"]) {
        Ok(Some(s)) if s.is_empty() => {}
        Ok(Some(_)) => return keep("uncommitted or untracked changes"),
        _ => return keep("can't read its status"),
    }
    match landed_reason(r, worktree, pr) {
        Ok(why) => remove_ok(why),
        Err(why) => keep(why),
    }
}

/// A PR kind as the cleanup check wants it (C-2).
pub fn pr_state(kind: &str) -> &'static str {
    match kind {
        "merged" => "MERGED",
        "closed" => "CLOSED",
        _ => "OPEN",
    }
}

/// The head commit of the branch's merged PR, asked of `gh` (C-2, CL-9).
pub fn merged_head(r: &Runner, repo: &str, branch: &str) -> Option<String> {
    let args = [
        "gh",
        "pr",
        "list",
        "-R",
        repo,
        "--head",
        branch,
        "--state",
        "merged",
        "--limit",
        "1",
        "--json",
        "headRefOid",
        "-q",
        ".[0].headRefOid",
    ];
    let o = r.run(&args, RunOpts::default()).ok()?;
    let oid = o.stdout.trim().to_string();
    (o.ok() && !oid.is_empty()).then_some(oid)
}

/// Removes a worktree, then its local branch (C-3). Never forced: git
/// refusing the branch (a squash merge) leaves it, with a note.
pub fn cleanup_remove(r: &Runner, worktree: &Path) -> Result<RemoveOutcome, GitError> {
    let top = git_out(r, worktree, &["rev-parse", "--show-toplevel"])?
        .ok_or_else(|| GitError::Failed(format!("not a git repo: {}", worktree.display())))?;
    let common = git_out(
        r,
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?
    .ok_or_else(|| GitError::Failed("no git dir".into()))?;
    let branch =
        git_out(r, worktree, &["symbolic-ref", "--short", "-q", "HEAD"])?.filter(|b| !b.is_empty());
    let common = Path::new(&common);
    let o = git(r, common, &["worktree", "remove", &top])?;
    if !o.ok() {
        return Err(GitError::Failed(o.stderr.trim().to_string()));
    }
    let Some(branch) = branch else {
        return Ok(RemoveOutcome {
            removed: true,
            branch_deleted: false,
            note: Some("detached HEAD: no branch to delete".into()),
        });
    };
    let d = git(r, common, &["branch", "-d", &branch])?;
    Ok(RemoveOutcome {
        removed: true,
        branch_deleted: d.ok(),
        note: (!d.ok()).then(|| format!("kept branch {branch}: {}", d.stderr.trim())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Runs plain git in tests, with a fixed identity and no user config.
    fn g(dir: &Path, args: &[&str]) -> String {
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
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    fn commit(dir: &Path, file: &str, text: &str) {
        fs::write(dir.join(file), text).unwrap();
        g(dir, &["add", file]);
        g(dir, &["commit", "-qm", file]);
    }

    /// A repo with one commit on main, canonical path.
    fn repo() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&p).unwrap();
        g(&p, &["init", "-q", "-b", "main"]);
        commit(&p, "a.txt", "a\n");
        (t, p)
    }

    fn add_worktree(repo: &Path, branch: &str) -> PathBuf {
        let wt = repo.parent().unwrap().join(format!("repo.{branch}"));
        g(
            repo,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", branch],
        );
        wt
    }

    #[test]
    fn parses_porcelain() {
        let text = "worktree /r\nHEAD abc\nbranch refs/heads/main\n\nworktree /r.x\nHEAD def\ndetached\n\nworktree /bare\nbare\n";
        let w = parse_worktrees(text);
        assert_eq!(w.len(), 3);
        assert_eq!(w[0].branch.as_deref(), Some("main"));
        assert_eq!(w[1].branch, None);
        assert!(w[2].bare);
    }

    #[test]
    fn lists_worktrees_main_first_and_finds_main_checkout() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let r = Runner::new();
        let all = worktrees(&r, &wt).unwrap();
        assert_eq!(all[0].path, p.to_str().unwrap());
        assert_eq!(all[1].branch.as_deref(), Some("feat"));
        assert_eq!(main_checkout(&r, &wt).as_deref(), p.to_str());
        assert_eq!(main_checkout(&r, Path::new("/")), None);
    }

    #[test]
    fn target_prefers_origin_head_then_falls_back() {
        let (t, p) = repo();
        let r = Runner::new();
        assert_eq!(target_branch(&r, &p).as_deref(), Some("main"));
        let remote = t.path().join("remote.git");
        g(
            t.path(),
            &[
                "clone",
                "-q",
                "--bare",
                p.to_str().unwrap(),
                remote.to_str().unwrap(),
            ],
        );
        g(&p, &["remote", "add", "origin", remote.to_str().unwrap()]);
        g(&p, &["fetch", "-q", "origin"]);
        assert_eq!(target_branch(&r, &p).as_deref(), Some("origin/main"));
        g(&p, &["remote", "set-head", "origin", "main"]);
        assert_eq!(target_branch(&r, &p).as_deref(), Some("origin/main"));
        let empty = t.path().join("empty");
        fs::create_dir(&empty).unwrap();
        g(&empty, &["init", "-q", "-b", "other"]);
        assert_eq!(target_branch(&r, &empty), None);
    }

    #[test]
    fn review_base_is_the_empty_tree_for_new_repos() {
        let t = tempfile::tempdir().unwrap();
        let r = Runner::new();
        let none = t.path().join("none");
        fs::create_dir(&none).unwrap();
        assert!(review_base(&r, &none).is_err());
        g(&none, &["init", "-q", "-b", "main"]);
        assert_eq!(review_base(&r, &none).unwrap().base, EMPTY_TREE);
        commit(&none, "a", "1");
        // No remote and the target is the current branch (R-11): HEAD, so a
        // clean checkout has nothing to review.
        let b = review_base(&r, &none).unwrap();
        assert_eq!(b.base, g(&none, &["rev-parse", "HEAD"]));
        assert_eq!(b.target, "main");
        assert!(!has_changes(&r, &none));
        assert_eq!(
            diffstat(&r, &none, &b.base).unwrap(),
            DiffStat {
                added: 0,
                removed: 0
            }
        );
        fs::write(none.join("a"), "1\n2\n").unwrap();
        fs::write(none.join("new"), "x\n").unwrap();
        assert!(has_changes(&r, &none));
        let d = review_diff(&r, &none, &b.base).unwrap();
        assert!(
            d.contains("+2") && d.contains("+x") && !d.contains("+a"),
            "{d}"
        );
        assert_eq!(
            diffstat(&r, &none, &b.base).unwrap(),
            DiffStat {
                added: 3,
                removed: 1
            }
        );
        assert_eq!(
            worktree_diffstat(&r, &none),
            diffstat(&r, &none, &b.base).ok()
        );
    }

    #[test]
    fn review_base_of_a_branch_is_the_fork_point() {
        let (_t, p) = repo();
        let fork = g(&p, &["rev-parse", "HEAD"]);
        let wt = add_worktree(&p, "feat");
        commit(&wt, "b.txt", "b\n");
        let b = review_base(&Runner::new(), &wt).unwrap();
        assert_eq!(
            (b.base.as_str(), b.target.as_str()),
            (fork.as_str(), "main")
        );
    }

    #[test]
    fn has_changes_sees_dirty_untracked_and_unmerged_commits() {
        let (_t, p) = repo();
        let r = Runner::new();
        let wt = add_worktree(&p, "feat");
        assert!(!has_changes(&r, &wt));
        fs::write(wt.join("new.txt"), "x").unwrap();
        assert!(has_changes(&r, &wt));
        fs::remove_file(wt.join("new.txt")).unwrap();
        assert!(!has_changes(&r, &wt));
        commit(&wt, "b.txt", "b");
        assert!(has_changes(&r, &wt));
        assert!(!has_changes(&r, Path::new("/")));
    }

    #[test]
    fn change_key_moves_with_commits_and_index() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let k1 = change_key(&wt).unwrap();
        assert_eq!(change_key(&wt).unwrap(), k1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        commit(&wt, "b.txt", "b");
        let k2 = change_key(&wt).unwrap();
        assert_ne!(k1, k2);
        assert!(change_key(&p).is_some());
        assert_eq!(change_key(Path::new("/")), None);
    }

    #[test]
    fn review_diff_has_all_three_kinds_and_leaves_the_index_alone() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let r = Runner::new();
        commit(&wt, "c.txt", "committed\n");
        fs::write(wt.join("a.txt"), "a\nchanged\n").unwrap();
        fs::write(wt.join("u.txt"), "untracked\n").unwrap();
        let before = g(&wt, &["status", "--porcelain"]);
        let base = review_base(&r, &wt).unwrap().base;
        let d = review_diff(&r, &wt, &base).unwrap();
        assert!(d.contains("+committed"), "{d}");
        assert!(d.contains("+changed"), "{d}");
        assert!(d.contains("+++ b/u.txt") && d.contains("+untracked"), "{d}");
        assert_eq!(g(&wt, &["status", "--porcelain"]), before);
        assert!(!g(&wt, &["diff", "--cached", "--name-only"]).contains("u.txt"));
    }

    #[test]
    fn diffstat_counts_committed_edited_and_untracked_lines() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let r = Runner::new();
        commit(&wt, "c.txt", "one\ntwo\nthree\n");
        fs::write(wt.join("a.txt"), "changed\n").unwrap();
        fs::write(wt.join("u.txt"), "x\ny").unwrap();
        fs::write(wt.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
        let before = g(&wt, &["status", "--porcelain"]);
        let s = worktree_diffstat(&r, &wt).unwrap();
        // a.txt: "a" replaced by "changed" (+1 -1); c.txt +3; u.txt +2.
        assert_eq!(
            s,
            DiffStat {
                added: 6,
                removed: 1
            }
        );
        assert_eq!(g(&wt, &["status", "--porcelain"]), before);
    }

    #[test]
    fn diffstat_of_a_clean_worktree_is_zero_and_of_a_non_repo_none() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let r = Runner::new();
        assert_eq!(
            worktree_diffstat(&r, &wt),
            Some(DiffStat {
                added: 0,
                removed: 0
            })
        );
        assert_eq!(worktree_diffstat(&r, Path::new("/")), None);
    }

    #[test]
    fn numstat_skips_binary_rows() {
        let s = parse_numstat("3\t1\ta\n-\t-\tb.png\n2\t0\tc\n");
        assert_eq!(
            s,
            DiffStat {
                added: 5,
                removed: 1
            }
        );
    }

    #[test]
    fn review_diff_in_a_new_repo_shows_everything_as_added() {
        let (_t, p) = repo();
        let d = review_diff(&Runner::new(), &p, EMPTY_TREE).unwrap();
        assert!(d.contains("+a"), "{d}");
    }

    #[test]
    fn owner_repo_reads_github_urls() {
        for (url, want) in [
            (
                "git@github.com:randuck-dev/slipway.git",
                Some("randuck-dev/slipway"),
            ),
            (
                "https://github.com/randuck-dev/slipway",
                Some("randuck-dev/slipway"),
            ),
            ("https://github.com/o/r.name.git/", Some("o/r.name")),
            ("ssh://git@github.com/o/r.git", Some("o/r")),
            ("https://gitlab.com/o/r.git", None),
            ("https://notgithub.com/o/r.git", None),
            ("git@github.com:onlyowner", None),
            ("http://github.com/o/r.git", Some("o/r")),
            ("/home/dev/github.com/acme/ledger.git", None),
            ("https://evil.example/github.com/acme/ledger.git", None),
            ("https://github.com.evil/acme/ledger.git", None),
            ("https://github.com/o/r/extra", None),
        ] {
            assert_eq!(owner_repo(url).as_deref(), want, "{url}");
        }
    }

    #[test]
    fn github_repo_comes_from_origin() {
        let (_t, p) = repo();
        let r = Runner::new();
        assert_eq!(github_repo(&r, &p), None);
        g(&p, &["remote", "add", "origin", "git@github.com:a/b.git"]);
        assert_eq!(github_repo(&r, &p).as_deref(), Some("a/b"));
    }

    fn verdict(wt: &Path, pr: Option<&PrInfo>, other: bool) -> Verdict {
        cleanup_check(&Runner::new(), wt, pr, other)
    }

    #[test]
    fn cleanup_keeps_what_it_should() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        assert!(verdict(&p, None, false).reason.contains("main checkout"));
        assert!(
            verdict(Path::new("/slipway/gone"), None, false)
                .reason
                .contains("no longer")
        );
        // No commits of its own: merged into main already.
        assert!(verdict(&wt, None, false).removable);
        assert!(verdict(&wt, None, true).reason.contains("another session"));
        fs::write(wt.join("u"), "x").unwrap();
        assert!(verdict(&wt, None, false).reason.contains("uncommitted"));
        fs::remove_file(wt.join("u")).unwrap();
        commit(&wt, "b", "b");
        assert!(verdict(&wt, None, false).reason.contains("not in main"));
        let open = PrInfo {
            state: "OPEN".into(),
            head_oid: None,
        };
        assert!(
            verdict(&wt, Some(&open), false)
                .reason
                .contains("still open")
        );
        g(&wt, &["checkout", "-q", "--detach"]);
        assert!(verdict(&wt, None, false).reason.contains("detached"));
    }

    #[test]
    fn landed_ignores_dirt_and_sessions_but_not_prs() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let r = Runner::new();
        // A fresh branch: the target contains it, but it's new, not landed.
        let fresh = landed_check(&r, &wt, None);
        assert!(
            !fresh.removable && fresh.reason.contains("nothing committed"),
            "{fresh:?}"
        );
        // Work committed on it and merged into the target: landed.
        commit(&wt, "a", "a");
        g(&p, &["merge", "-q", "--ff-only", "feat"]);
        assert!(landed_check(&r, &wt, None).removable);
        // Removability is a separate thing (C-11): dirt keeps it, landing stays.
        fs::write(wt.join("u"), "x").unwrap();
        assert!(landed_check(&r, &wt, None).removable);
        assert!(!cleanup_check(&r, &wt, None, false).removable);
        let open = PrInfo {
            state: "OPEN".into(),
            head_oid: None,
        };
        assert!(!landed_check(&r, &wt, Some(&open)).removable);
        assert!(!landed_check(&r, &p, None).removable, "main checkout");
        fs::remove_file(wt.join("u")).unwrap();
        commit(&wt, "b", "b");
        assert!(!landed_check(&r, &wt, None).removable);
        let head = g(&wt, &["rev-parse", "HEAD"]);
        let merged = PrInfo {
            state: "MERGED".into(),
            head_oid: Some(head),
        };
        assert!(landed_check(&r, &wt, Some(&merged)).removable);
    }

    #[test]
    fn cleanup_merged_pr_needs_all_commits() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        commit(&wt, "b", "b");
        let head = g(&wt, &["rev-parse", "HEAD"]);
        let merged = |oid: Option<&str>| PrInfo {
            state: "merged".into(),
            head_oid: oid.map(str::to_string),
        };
        assert!(verdict(&wt, Some(&merged(Some(&head))), false).removable);
        assert!(
            verdict(&wt, Some(&merged(None)), false)
                .reason
                .contains("can't tell")
        );
        // A commit made after the merge is not in the PR.
        let old = head.clone();
        commit(&wt, "c", "c");
        let v = verdict(&wt, Some(&merged(Some(&old))), false);
        assert!(
            !v.removable && v.reason.contains("has commits not in it"),
            "{v:?}"
        );
    }

    #[test]
    fn cleanup_removes_worktree_and_branch() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        let out = cleanup_remove(&Runner::new(), &wt).unwrap();
        assert_eq!(
            out,
            RemoveOutcome {
                removed: true,
                branch_deleted: true,
                note: None
            }
        );
        assert!(!wt.exists());
        assert!(g(&p, &["branch", "--list", "feat"]).is_empty());
    }

    #[test]
    fn cleanup_keeps_a_branch_git_refuses_to_delete() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        commit(&wt, "b", "b");
        let out = cleanup_remove(&Runner::new(), &wt).unwrap();
        assert!(out.removed && !out.branch_deleted);
        assert!(out.note.unwrap().starts_with("kept branch feat"));
        assert!(!g(&p, &["branch", "--list", "feat"]).is_empty());
    }

    #[test]
    fn cleanup_never_forces() {
        let (_t, p) = repo();
        let wt = add_worktree(&p, "feat");
        fs::write(wt.join("u"), "x").unwrap();
        assert!(cleanup_remove(&Runner::new(), &wt).is_err());
        assert!(wt.exists());
        assert!(cleanup_remove(&Runner::new(), &p).is_err());
    }
}
