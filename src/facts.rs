//! Session facts (spec F-1 … F-10): the session files and touched files in
//! the state dir, `atlas report`, and finding a path's git worktree.

/// `atlas report`: one report on stdin (spec F-2 … F-10). Returns the exit code.
pub fn cmd_report(_stdin: &str) -> i32 {
    eprintln!("atlas: not built yet");
    1
}
