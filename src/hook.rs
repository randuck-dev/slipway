//! `slipway hook claude` (spec F-11, F-12): Claude Code hook JSON → report.
use crate::facts::{Report, apply_report};
use crate::history::clean;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::process::Command;

/// Tail sizes tried when looking for the pending tool call (F-14): the
/// common case is in the first, a huge Write input may need the second.
const TAIL_SIZES: [u64; 2] = [64 * 1024, 2 * 1024 * 1024];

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
            let message = text(v, "message");
            let detail = if asks_permission(v) {
                permission_detail(message, text(v, "transcript_path"))
            } else {
                message.to_owned()
            };
            ("input", detail)
        }
        _ => return None,
    })
}

/// Whether a Notification asks for permission (F-14).
fn asks_permission(v: &Value) -> bool {
    text(v, "notification_type") == "permission_prompt" || text(v, "message").contains("permission")
}

/// The last `n` bytes of a file as text (from the first full line when cut).
fn tail(path: &str, n: u64) -> Option<(String, bool)> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(n);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    Some((text, start == 0))
}

/// What a tool call is about: a command, a path, else the tool's name (F-14).
fn tool_subject(name: &str, input: &Value) -> String {
    let field = |k: &str| text(input, k);
    let subject = match name {
        "Bash" => field("command"),
        "Edit" | "Write" | "MultiEdit" => field("file_path"),
        "NotebookEdit" => field("notebook_path"),
        _ => "",
    };
    if subject.is_empty() {
        name.to_owned()
    } else {
        subject.to_owned()
    }
}

/// The last tool call of a transcript tail that has no result yet (F-14).
fn pending_in(body: &str, complete: bool) -> Option<String> {
    let mut lines: Vec<&str> = body.lines().collect();
    if !complete && !lines.is_empty() {
        lines.remove(0); // cut mid-line
    }
    let mut resolved: HashSet<String> = HashSet::new();
    for line in lines.iter().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(items) = v.pointer("/message/content").and_then(Value::as_array) else {
            continue;
        };
        for item in items.iter().rev() {
            let id = text(item, "id");
            match text(item, "type") {
                "tool_result" => {
                    resolved.insert(text(item, "tool_use_id").to_owned());
                }
                "tool_use" if !resolved.contains(id) => {
                    let input = item.get("input").unwrap_or(&Value::Null);
                    return Some(tool_subject(text(item, "name"), input));
                }
                _ => {}
            }
        }
    }
    None
}

/// The pending tool call at the end of the transcript, read from its tail (F-14).
pub fn pending_tool(transcript: &str) -> Option<String> {
    TAIL_SIZES.iter().find_map(|n| {
        let (body, complete) = tail(transcript, *n)?;
        pending_in(&body, complete)
    })
}

/// A permission request's detail: the message, then what it is about (F-14).
fn permission_detail(message: &str, transcript: &str) -> String {
    match pending_tool(transcript) {
        Some(what) => format!("{}: {}", clean(message), clean(&what)),
        None => message.to_owned(),
    }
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
    let field = |line: &str, kind: &str, key: &str| -> Option<String> {
        if !line.contains(kind) {
            return None;
        }
        let v: Value = serde_json::from_str(line).ok()?;
        let s = v.get(key)?.as_str()?;
        (!s.is_empty()).then(|| s.to_owned())
    };
    let mut file = File::open(transcript).ok()?;
    let len = file.metadata().ok()?.len();
    let mut pos = len;
    let mut carry = Vec::new();
    const CHUNK: u64 = 64 * 1024;
    while pos > 0 {
        let start = pos.saturating_sub(CHUNK);
        let n = (pos - start) as usize;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut data = vec![0u8; n];
        file.read_exact(&mut data).ok()?;
        data.extend_from_slice(&carry);
        let mut end = data.len();
        while let Some(rel) = data[..end].iter().rposition(|&b| b == b'\n') {
            let line = &data[rel + 1..end];
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if let Ok(s) = std::str::from_utf8(line)
                && let Some(v) = field(s, "\"custom-title\"", "customTitle")
            {
                return Some(v);
            }
            end = rel;
        }
        data.truncate(end);
        carry = data;
        pos = start;
    }
    if !carry.is_empty() {
        let line = carry.strip_suffix(b"\r").unwrap_or(&carry);
        if let Ok(s) = std::str::from_utf8(line)
            && let Some(v) = field(s, "\"custom-title\"", "customTitle")
        {
            return Some(v);
        }
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut rd = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        if rd.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        if let Ok(s) = std::str::from_utf8(&line)
            && let Some(v) = field(s, "\"last-prompt\"", "lastPrompt")
        {
            return Some(v);
        }
    }
    None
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

/// `slipway hook claude` (spec F-11, F-12). Always returns 0.
pub fn cmd_hook_claude(stdin: &str) -> i32 {
    let result = to_report(stdin).and_then(|r| match r {
        Some(r) => apply_report(&crate::paths::state_dir(), &r, crate::paths::now()),
        None => Ok(()),
    });
    if let Err(e) = result {
        eprintln!("slipway hook: {e}");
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

    fn fixture(lines: &[&str]) -> (tempfile::TempDir, String) {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("t.jsonl");
        std::fs::write(&f, lines.join("\n") + "\n").unwrap();
        let p = f.to_str().unwrap().to_owned();
        (t, p)
    }

    const USE_BASH: &str = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"ok"},{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"cargo test\n--all"}}]}}"#;
    const USE_EDIT: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/home/dev/ledger/src/a.rs"}}]}}"#;
    const RESULT_1: &str = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"done"}]}}"#;

    #[test]
    fn pending_tool_is_the_unanswered_call() {
        let (_t, p) = fixture(&[USE_EDIT, RESULT_1, USE_BASH]);
        assert_eq!(pending_tool(&p).as_deref(), Some("cargo test\n--all"));
        // Answered calls are not pending; the earlier unanswered one is.
        let (_t, p) = fixture(&[USE_EDIT, USE_BASH, RESULT_1]);
        assert_eq!(pending_tool(&p).as_deref(), Some("cargo test\n--all"));
        let (_t, p) = fixture(&[USE_EDIT]);
        assert_eq!(
            pending_tool(&p).as_deref(),
            Some("/home/dev/ledger/src/a.rs")
        );
        let (_t, p) = fixture(&[USE_EDIT, RESULT_1]);
        assert_eq!(pending_tool(&p), None);
        assert_eq!(pending_tool("/nonexistent"), None);
    }

    #[test]
    fn other_tools_give_their_name() {
        let other = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t9","name":"WebFetch","input":{"url":"https://example.com"}}]}}"#;
        let (_t, p) = fixture(&[other]);
        assert_eq!(pending_tool(&p).as_deref(), Some("WebFetch"));
    }

    #[test]
    fn pending_tool_reads_only_the_tail() {
        let filler = format!(
            r#"{{"type":"user","message":{{"content":"{}"}}}}"#,
            "x".repeat(200)
        );
        let mut lines = vec![USE_EDIT.to_owned()];
        lines.extend(std::iter::repeat_n(filler, 600)); // > 64 KiB after the call
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (_t, p) = fixture(&refs);
        // Beyond the first window, the second finds it.
        assert_eq!(
            pending_tool(&p).as_deref(),
            Some("/home/dev/ledger/src/a.rs")
        );
    }

    #[test]
    fn permission_requests_get_what_they_are_about() {
        let (_t, p) = fixture(&[USE_BASH]);
        let ev = |msg: &str, extra: &str| {
            let j = serde_json::json!({"hook_event_name":"Notification","session_id":"s","message":msg,"transcript_path":p});
            let mut j = j;
            if !extra.is_empty() {
                j["notification_type"] = extra.into();
            }
            to_report(&j.to_string()).unwrap().unwrap().detail.unwrap()
        };
        assert_eq!(
            ev("Claude needs your permission to use Bash", ""),
            "Claude needs your permission to use Bash: cargo test --all"
        );
        assert!(ev("anything", "permission_prompt").ends_with(": cargo test --all"));
        // Other notifications stay as they are.
        assert_eq!(
            ev("Claude is waiting for your input", ""),
            "Claude is waiting for your input"
        );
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
        // Large file: the last custom title near the end still wins.
        let mut big = String::from("{\"type\":\"last-prompt\",\"lastPrompt\":\"p1\"}\n");
        for _ in 0..5000 {
            big.push_str("{\"type\":\"user\",\"message\":{\"content\":\"x\"}}\n");
        }
        big.push_str("{\"type\":\"custom-title\",\"customTitle\":\"a\"}\n");
        big.push_str("{\"type\":\"custom-title\",\"customTitle\":\"b\"}\n");
        std::fs::write(&f, big).unwrap();
        assert_eq!(transcript_title(f.to_str().unwrap()).as_deref(), Some("b"));
    }

    #[test]
    fn recognises_claude_process_names() {
        assert!(is_claude("claude"));
        assert!(is_claude("/Users/x/.local/share/claude/versions/2.1.0"));
        assert!(is_claude(".claude-wrapped"));
        assert!(!is_claude("zsh"));
    }
}
