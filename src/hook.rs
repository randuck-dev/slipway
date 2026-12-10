//! `atlas hook claude` (spec F-11, F-12): Claude Code hook JSON → report.
use crate::facts::{Report, apply_report};
use serde_json::Value;
use std::process::Command;

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The state and detail an event maps to; None for events to ignore (F-11).
fn event_state(v: &Value) -> Option<(&'static str, String)> {
    Some(match text(v, "hook_event_name") {
        "SessionStart" | "Stop" => ("done", String::new()),
        "UserPromptSubmit" | "PostToolUse" => ("working", String::new()),
        "SessionEnd" => ("ended", String::new()),
        "Notification" if text(v, "notification_type") != "idle_prompt" => {
            ("input", text(v, "message").to_owned())
        }
        _ => return None,
    })
}

/// The tool's edited file and shell command, for PostToolUse (spec F-11).
fn tool_use(v: &Value) -> (Vec<String>, Vec<String>) {
    let input = v.get("tool_input").unwrap_or(&Value::Null);
    match text(v, "tool_name") {
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            let path = [text(input, "file_path"), text(input, "notebook_path")]
                .into_iter()
                .find(|p| !p.is_empty());
            (path.map(str::to_owned).into_iter().collect(), Vec::new())
        }
        "Bash" => {
            let cmd = text(input, "command");
            (
                Vec::new(),
                (!cmd.is_empty())
                    .then(|| cmd.to_owned())
                    .into_iter()
                    .collect(),
            )
        }
        _ => (Vec::new(), Vec::new()),
    }
}

/// The title a transcript gives: its last `custom-title`, else its first
/// `last-prompt` (spec F-11).
pub fn transcript_title(transcript: &str) -> Option<String> {
    let body = std::fs::read_to_string(transcript).ok()?;
    let field = |line: &str, kind: &str, key: &str| -> Option<String> {
        if !line.contains(kind) {
            return None;
        }
        let v: Value = serde_json::from_str(line).ok()?;
        let s = v.get(key)?.as_str()?;
        (!s.is_empty()).then(|| s.to_owned())
    };
    let custom = body
        .lines()
        .rev()
        .find_map(|l| field(l, "\"custom-title\"", "customTitle"));
    custom.or_else(|| {
        body.lines()
            .find_map(|l| field(l, "\"last-prompt\"", "lastPrompt"))
    })
}

fn ps(field: &str, pid: u32) -> Option<String> {
    let out = Command::new("ps")
        .args(["-o", &format!("{field}="), "-p", &pid.to_string()])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then_some(s)
}

fn is_claude(comm: &str) -> bool {
    let base = comm.rsplit('/').next().unwrap_or(comm);
    crate::harness::by_name(crate::harness::DEFAULT).is_some_and(|h| h.is_process(base))
        || comm.contains("claude")
}

/// The nearest ancestor process named claude, else the parent (spec F-11).
/// Looks at most 5 steps up.
fn claude_pid() -> u32 {
    let parent = std::os::unix::process::parent_id();
    let mut pid = parent;
    for _ in 0..5 {
        if pid <= 1 {
            break;
        }
        if ps("comm", pid).is_some_and(|c| is_claude(&c)) {
            return pid;
        }
        match ps("ppid", pid).and_then(|p| p.parse().ok()) {
            Some(next) => pid = next,
            None => break,
        }
    }
    parent
}

/// Turns Claude's hook JSON into a report; None for events to ignore.
fn to_report(input: &str) -> Result<Option<Report>, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("expected a JSON object".into());
    }
    let sid = text(&v, "session_id");
    if sid.is_empty() {
        return Err("missing session_id".into());
    }
    let Some((state, detail)) = event_state(&v) else {
        return Ok(None);
    };
    let post_tool = text(&v, "hook_event_name") == "PostToolUse";
    let prompt = text(&v, "prompt");
    let transcript = text(&v, "transcript_path");
    // Titles are looked up on turn boundaries only; PostToolUse stays cheap.
    let title = if post_tool {
        String::new()
    } else {
        transcript_title(transcript).unwrap_or_else(|| prompt.to_owned())
    };
    let (edited, commands) = if post_tool {
        tool_use(&v)
    } else {
        Default::default()
    };
    let pid = if state == "ended" { 0 } else { claude_pid() };
    Ok(Some(Report {
        harness: Some(crate::harness::DEFAULT.to_owned()),
        session_id: Some(sid.to_owned()),
        state: Some(state.to_owned()),
        cwd: Some(text(&v, "cwd").to_owned()),
        pid: Some(i64::from(pid)),
        pane: Some(std::env::var("TMUX_PANE").unwrap_or_default()),
        transcript: Some(transcript.to_owned()),
        title: Some(title),
        detail: Some(detail),
        prompt: Some(prompt.to_owned()),
        edited,
        commands,
    }))
}

/// `atlas hook claude` (spec F-11, F-12). Always returns 0.
pub fn cmd_hook_claude(stdin: &str) -> i32 {
    let result = to_report(stdin).and_then(|r| match r {
        Some(r) => apply_report(&crate::paths::state_dir(), &r, crate::paths::now()),
        None => Ok(()),
    });
    if let Err(e) = result {
        eprintln!("atlas hook: {e}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_events_to_states() {
        let state = |j: &str| {
            to_report(j)
                .unwrap()
                .map(|r| (r.state.unwrap(), r.detail.unwrap()))
        };
        let ev = |e: &str| format!(r#"{{"hook_event_name":"{e}","session_id":"s"}}"#);
        assert_eq!(state(&ev("Stop")), Some(("done".into(), String::new())));
        assert_eq!(state(&ev("SessionStart")).unwrap().0, "done");
        assert_eq!(state(&ev("UserPromptSubmit")).unwrap().0, "working");
        assert_eq!(state(&ev("SessionEnd")).unwrap().0, "ended");
        assert_eq!(state(&ev("PreToolUse")), None);
        let n = r#"{"hook_event_name":"Notification","session_id":"s","message":"m"}"#;
        assert_eq!(state(n), Some(("input".into(), "m".into())));
        let idle = r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","session_id":"s"}"#;
        assert_eq!(state(idle), None);
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(to_report("{oops").is_err());
        assert_eq!(to_report("{}").unwrap_err(), "missing session_id");
        assert!(to_report("[]").is_err());
    }

    #[test]
    fn tools_give_edited_and_commands() {
        let r = |j: &str| to_report(j).unwrap().unwrap();
        let w = r(
            r#"{"hook_event_name":"PostToolUse","session_id":"s","tool_name":"Write","tool_input":{"file_path":"/a/b"}}"#,
        );
        assert_eq!((w.edited, w.commands), (vec!["/a/b".to_owned()], vec![]));
        let n = r(
            r#"{"hook_event_name":"PostToolUse","session_id":"s","tool_name":"NotebookEdit","tool_input":{"notebook_path":"/a/n.ipynb"}}"#,
        );
        assert_eq!(n.edited, ["/a/n.ipynb"]);
        let b = r(
            r#"{"hook_event_name":"PostToolUse","session_id":"s","tool_name":"Bash","tool_input":{"command":"cd /x"}}"#,
        );
        assert_eq!(b.commands, ["cd /x"]);
        let other = r(
            r#"{"hook_event_name":"PostToolUse","session_id":"s","tool_name":"Read","tool_input":{"file_path":"/a"}}"#,
        );
        assert!(other.edited.is_empty() && other.commands.is_empty());
        // Edits are only read from PostToolUse.
        let p = r(
            r#"{"hook_event_name":"Stop","session_id":"s","tool_name":"Write","tool_input":{"file_path":"/a"}}"#,
        );
        assert!(p.edited.is_empty());
    }

    #[test]
    fn transcript_title_prefers_last_custom_title() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("t.jsonl");
        std::fs::write(&f, "{\"type\":\"last-prompt\",\"lastPrompt\":\"p1\"}\n{\"type\":\"custom-title\",\"customTitle\":\"a\"}\n{\"type\":\"custom-title\",\"customTitle\":\"b\"}\n").unwrap();
        assert_eq!(transcript_title(f.to_str().unwrap()).as_deref(), Some("b"));
        std::fs::write(&f, "{\"type\":\"last-prompt\",\"lastPrompt\":\"p1\"}\n{\"type\":\"last-prompt\",\"lastPrompt\":\"p2\"}\n").unwrap();
        assert_eq!(transcript_title(f.to_str().unwrap()).as_deref(), Some("p1"));
        assert_eq!(transcript_title("/nonexistent"), None);
    }

    #[test]
    fn recognises_claude_process_names() {
        assert!(is_claude("claude"));
        assert!(is_claude("/Users/x/.local/share/claude/versions/2.1.0"));
        assert!(is_claude(".claude-wrapped"));
        assert!(!is_claude("zsh"));
    }
}
