//! Notes (spec R-4 … R-7): storage and the message `s` sends.
use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static NOTES_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    NOTES_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A review note on lines of one file in one worktree (spec R-5). Key order matters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub worktree: String,
    pub file: String,
    pub start: u32,
    pub end: u32,
    pub text: String,
}

/// `$SLIPWAY_DATA_DIR/notes/<id>.json` (spec R-5); ids that could leave the folder are refused.
fn file(id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err(format!("bad notes id \"{id}\""));
    }
    Ok(paths::data_dir().join("notes").join(format!("{id}.json")))
}

/// The canonical form of a worktree path, so a note counts, shows and is
/// sent whichever way its path was spelled (symlinks, trailing slash).
pub fn canon_path(p: &str) -> String {
    crate::collect::canon(p)
}

/// Notes of a session; empty when there are none or the file is unreadable
/// (spec R-5). Worktree paths come back canonical, so every reader matches
/// them to worktrees the same way (REVIEW-productivity bug 7).
pub fn load(id: &str) -> Vec<Note> {
    load_path(&file(id).unwrap_or_default())
}

fn load_path(path: &Path) -> Vec<Note> {
    let notes: Vec<Note> = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    notes
        .into_iter()
        .map(|n| Note {
            worktree: canon_path(&n.worktree),
            ..n
        })
        .collect()
}

/// Writes through a temp file so a reader never sees half a file.
fn save(path: &Path, notes: &[Note]) -> Result<(), String> {
    if notes.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(notes).map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(
        "{name}.{}.{}.tmp",
        std::process::id(),
        fastrand::u64(..)
    ));
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Appends a note (spec R-4, R-5).
pub fn add(id: &str, mut note: Note) -> Result<(), String> {
    note.worktree = canon_path(&note.worktree);
    add_path(&file(id)?, note)
}

fn add_path(path: &Path, mut note: Note) -> Result<(), String> {
    note.worktree = canon_path(&note.worktree);
    let _g = lock();
    let mut notes = load_path(path);
    notes.push(note);
    save(path, &notes)
}

/// Deletes all notes of a session (spec R-7).
pub fn clear(id: &str) -> Result<(), String> {
    let path = file(id)?;
    let _g = lock();
    save(&path, &[])
}

/// Stable id for an idle worktree (spec R-5): "wt-" and the FNV-1a hash of its path.
pub fn idle_id(worktree_path: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in worktree_path.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("wt-{h:016x}")
}

fn label(worktree: &str) -> &str {
    Path::new(worktree)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(worktree)
}

/// The message `s` sends (spec R-6): per worktree (in order of first note) a
/// "## folder" heading and "- file:line: text" lines; None without notes.
pub fn message(notes: &[Note], only_worktree: Option<&str>) -> Option<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let only = only_worktree.map(canon_path);
    for n in notes
        .iter()
        .filter(|n| only.as_deref().is_none_or(|w| canon_path(&n.worktree) == w))
    {
        let place = if n.end > n.start {
            format!("{}-{}", n.start, n.end)
        } else {
            n.start.to_string()
        };
        let item = format!("- {}:{place}: {}", n.file, n.text);
        let wt = canon_path(&n.worktree);
        match groups.iter_mut().find(|(w, _)| *w == wt) {
            Some((_, items)) => items.push(item),
            None => groups.push((wt, vec![item])),
        }
    }
    if groups.is_empty() {
        return None;
    }
    let blocks: Vec<String> = groups
        .iter()
        .map(|(w, items)| format!("## {}\n{}", label(w), items.join("\n")))
        .collect();
    Some(blocks.join("\n\n"))
}

/// `slipway notes message <id>` (spec R-6).
pub fn cmd_message(id: &str) -> i32 {
    match message(&load(id), None) {
        Some(m) => {
            println!("{m}");
            0
        }
        None => {
            eprintln!("slipway: no notes for {id}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(w: &str, f: &str, s: u32, e: u32) -> Note {
        Note {
            worktree: w.into(),
            file: f.into(),
            start: s,
            end: e,
            text: "t".into(),
        }
    }

    #[test]
    fn groups_in_first_note_order() {
        let n = [
            note("/w/a", "x", 1, 1),
            note("/w/b", "y", 2, 4),
            note("/w/a", "z", 3, 3),
        ];
        assert_eq!(
            message(&n, None).unwrap(),
            "## a\n- x:1: t\n- z:3: t\n\n## b\n- y:2-4: t"
        );
    }

    #[test]
    fn only_worktree_filters() {
        let n = [note("/w/a", "x", 1, 1), note("/w/b", "y", 2, 2)];
        assert_eq!(message(&n, Some("/w/b")).unwrap(), "## b\n- y:2: t");
        assert!(message(&n, Some("/w/c")).is_none());
        assert!(message(&[], None).is_none());
    }

    #[test]
    fn noncanonical_paths_agree_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let canon = canon_path(real.to_str().unwrap());
        let spelled = format!("{}/", link.display());
        assert_eq!(canon_path(&spelled), canon);
        // A note written with a non-canonical path is matched and grouped with canonical ones.
        let n = [note(&spelled, "x", 1, 1), note(&canon, "y", 2, 2)];
        assert_eq!(
            message(&n, Some(&canon)).unwrap(),
            "## real\n- x:1: t\n- y:2: t"
        );
        assert_eq!(message(&n, Some(&spelled)), message(&n, Some(&canon)));
    }

    #[test]
    fn idle_id_is_stable_and_distinct() {
        assert_eq!(idle_id("/a"), idle_id("/a"));
        assert_ne!(idle_id("/a"), idle_id("/b"));
        assert!(idle_id("/a").starts_with("wt-"));
    }

    #[test]
    fn bad_ids_refused() {
        assert!(file("../x").is_err());
        assert!(file("a/b").is_err());
    }

    #[test]
    fn storage_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes/s.json");
        save(&path, &[note("/w/a", "x", 1, 1)]).unwrap();
        let back: Vec<Note> =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.len(), 1);
        save(&path, &[]).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn concurrent_adds_do_not_lose_notes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes/s.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..20 {
                        add_path(&path, note("/w/a", &format!("{t}-{i}"), i, i)).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(load_path(&path).len(), 160);
    }
}
