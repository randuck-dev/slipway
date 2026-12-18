//! `slipway history` (spec HI-1 … HI-5) over every harness's history.
use crate::facts;
use crate::harness::{self, Conversation, Harness};
use crate::paths;
use std::path::{Path, PathBuf};

/// Tabs and line breaks become one space, at most 200 characters (spec F-3).
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_break = false;
    for c in s.chars() {
        if matches!(c, '\t' | '\r' | '\n') {
            if !in_break {
                out.push(' ');
            }
            in_break = true;
        } else {
            out.push(c);
            in_break = false;
        }
    }
    out.chars().take(200).collect()
}

pub fn untitled(short: &str) -> String {
    format!("(untitled) {short}")
}

/// The file's text and modification time; None when empty or unreadable.
pub fn file_meta(file: &Path) -> Option<(String, i64)> {
    let text = std::fs::read_to_string(file).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    let modified = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Some((text, modified))
}

/// Every `*.jsonl` file one level below a harness's history root.
fn history_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(dirs) = std::fs::read_dir(root) else {
        return files;
    };
    for dir in dirs.flatten().filter(|d| d.path().is_dir()) {
        let Ok(entries) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        files.extend(
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "jsonl") && p.is_file()),
        );
    }
    files
}

/// Reads the files with a few threads: a machine can hold thousands.
fn read_all(h: &'static dyn Harness, files: &[PathBuf]) -> Vec<Conversation> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    let chunk = files.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .filter_map(|f| h.read_conversation(f))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_default())
            .collect()
    })
}

/// Whether a conversation's folder still counts (spec HI-4): it exists, is
/// inside a git worktree and isn't a temp folder.
fn is_live_folder(cwd: &str) -> bool {
    let p = Path::new(cwd);
    !cwd.is_empty() && p.is_dir() && !facts::is_temp(p) && facts::worktree_root(p).is_some()
}

/// Every conversation of every harness whose history folder exists under
/// `home` (spec HI-1 … HI-5), newest first, or by file with `by_path`.
pub fn scan(home: &Path, all: bool, by_path: bool) -> Vec<Conversation> {
    let mut out = Vec::new();
    for h in harness::all() {
        let Some(root) = h.history_root(home) else {
            continue;
        };
        let found = read_all(*h, &history_files(&root));
        out.extend(found.into_iter().filter(|c| all || is_live_folder(&c.cwd)));
    }
    if by_path {
        out.sort_by(|a, b| a.file.cmp(&b.file));
    } else {
        out.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.file.cmp(&b.file))
        });
    }
    out
}

/// `slipway history --json [--all] [--sort path]` (spec HI-1 … HI-5).
pub fn cmd_history(all: bool, sort_by_path: bool) -> i32 {
    let found = scan(&paths::home(), all, sort_by_path);
    match serde_json::to_string_pretty(&found) {
        Ok(json) => {
            println!("{json}");
            0
        }
        Err(e) => {
            eprintln!("slipway history: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude_file(home: &Path, dir: &str, id: &str, cwd: &str, mtime: i64) {
        let d = home.join(".claude/projects").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(format!("{id}.jsonl"));
        std::fs::write(&f, format!("{{\"type\":\"user\",\"cwd\":\"{cwd}\"}}\n")).unwrap();
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime as u64);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn sorts_by_modified_then_path_and_filters_folders() {
        // The folders must not be in a temp dir (spec HI-4), so work under target/.
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&base).unwrap();
        let t = tempfile::tempdir_in(base).unwrap();
        if facts::is_temp(t.path()) {
            return;
        }
        let home = t.path();
        let repo = home.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let repo_s = repo.to_str().unwrap();
        claude_file(home, "-a", "old", repo_s, 100);
        claude_file(home, "-a", "new", repo_s, 200);
        claude_file(home, "-b", "tie", repo_s, 200);
        claude_file(home, "-b", "gone", "/nonexistent/folder", 400);
        std::fs::write(home.join(".claude/projects/-b/empty.jsonl"), "").unwrap();
        let ids = |v: Vec<Conversation>| v.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(scan(home, false, false)), ["new", "tie", "old"]);
        assert_eq!(ids(scan(home, true, false)), ["gone", "new", "tie", "old"]);
        assert_eq!(ids(scan(home, false, true)), ["new", "old", "tie"]);
    }

    #[test]
    fn no_history_folders_gives_nothing() {
        let t = tempfile::tempdir().unwrap();
        assert!(scan(t.path(), true, false).is_empty());
    }
}
