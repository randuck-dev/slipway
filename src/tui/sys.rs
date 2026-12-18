//! The few things the TUI does on this machine itself: tmux, `open`, `pbcopy`.
use std::io::Write;
use std::process::{Command, Stdio};

/// Rename the current tmux window (spec: the TUI lives in a window named "slipway").
pub fn rename_window(name: &str) {
    let pane = std::env::var("TMUX_PANE").unwrap_or_default();
    let mut cmd = Command::new("tmux");
    cmd.arg("rename-window");
    if !pane.is_empty() {
        cmd.args(["-t", &pane]);
    }
    let _ = cmd
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The tmux client this TUI runs in (passed to the server as `client`), when inside tmux.
pub fn client_name() -> Option<String> {
    std::env::var_os("TMUX")?;
    let mut cmd = Command::new("tmux");
    cmd.args(["display-message", "-p"]);
    if let Ok(pane) = std::env::var("TMUX_PANE") {
        cmd.args(["-t", &pane]);
    }
    let out = cmd
        .arg("#{client_name}")
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !name.is_empty()).then_some(name)
}

/// Single-quote a word for the shell.
pub fn shq(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The shell command that opens `file` at `line` in the editor.
pub fn editor_command(editor: &str, file: &str, line: u32) -> String {
    format!("exec {editor} +{line} {}", shq(file))
}

/// Open a file at a line in $EDITOR in a new tmux window in the worktree (spec R-1).
pub fn open_editor(worktree: &str, file: &str, line: u32) -> Result<(), String> {
    if std::env::var_os("TMUX").is_none() {
        return Err("not inside tmux: cannot open a window".to_string());
    }
    let editor = std::env::var("EDITOR")
        .ok()
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "nvim".into());
    let out = Command::new("tmux")
        .args([
            "new-window",
            "-c",
            worktree,
            &editor_command(&editor, file, line),
        ])
        .output()
        .map_err(|e| format!("tmux: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "tmux: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// `open <url>` (spec T-6 o).
pub fn open_url(url: &str) -> Result<(), String> {
    Command::new("open")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot run open: {e}"))
}

/// Put text on the clipboard with `pbcopy` (spec T-6 y).
pub fn copy(text: &str) -> Result<(), String> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run pbcopy: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("pbcopy: {e}"))?;
    }
    child.wait().map(|_| ()).map_err(|e| format!("pbcopy: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_for_the_shell() {
        assert_eq!(shq("a b"), "'a b'");
        assert_eq!(shq("it's"), r"'it'\''s'");
        assert_eq!(
            editor_command("nvim", "src/a b.rs", 7),
            "exec nvim +7 'src/a b.rs'"
        );
    }
}
