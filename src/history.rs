//! `atlas history` (spec HI-1 … HI-5) over every harness's history.
use std::path::Path;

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

/// `atlas history --json [--all] [--sort path]` (spec HI-1 … HI-5).
pub fn cmd_history(_all: bool, _sort_by_path: bool) -> i32 {
    eprintln!("atlas: not built yet");
    1
}
