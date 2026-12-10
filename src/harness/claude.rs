//! Claude Code adapter.
use super::{Conversation, Harness};
use crate::history::{clean, file_meta, untitled};
use std::path::{Path, PathBuf};

pub struct Claude;

impl Harness for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }
    fn executable(&self) -> &'static str {
        "claude"
    }
    fn is_process(&self, comm: &str) -> bool {
        matches!(comm, "claude" | ".claude-wrapped")
    }
    fn start(&self, name: &str) -> Vec<String> {
        vec!["claude".into(), "-n".into(), name.into()]
    }
    fn continue_cmd(&self) -> Vec<String> {
        vec!["claude".into(), "--continue".into()]
    }
    fn resume(&self, id: &str) -> Vec<String> {
        vec!["claude".into(), "--resume".into(), id.into()]
    }
    fn short_id(&self, id: &str) -> String {
        id.chars().take(6).collect()
    }
    fn history_root(&self, home: &Path) -> Option<PathBuf> {
        Some(home.join(".claude/projects"))
    }
    fn read_conversation(&self, file: &Path) -> Option<Conversation> {
        let (text, modified) = file_meta(file)?;
        let id = file.file_stem()?.to_string_lossy().into_owned();
        let (mut cwd, mut custom, mut ai, mut agent, mut first_prompt) =
            (None, None, None, None, None);
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let s = |k: &str| {
                v.get(k)
                    .and_then(|x| x.as_str())
                    .filter(|x| !x.is_empty())
                    .map(str::to_owned)
            };
            if cwd.is_none() {
                cwd = s("cwd");
            }
            match v.get("type").and_then(|t| t.as_str()) {
                Some("custom-title") => custom = s("customTitle").or(custom),
                Some("ai-title") => ai = s("aiTitle").or(ai),
                Some("agent-name") => agent = s("agentName").or(s("name")).or(agent),
                Some("last-prompt") if first_prompt.is_none() => first_prompt = s("lastPrompt"),
                _ => {}
            }
        }
        let title = custom
            .or(ai)
            .or(agent)
            .or(first_prompt)
            .map(|t| clean(&t))
            .unwrap_or_else(|| untitled(&self.short_id(&id)));
        Some(Conversation {
            harness: "claude".into(),
            id,
            cwd: cwd.unwrap_or_default(),
            title,
            file: file.to_string_lossy().into_owned(),
            modified,
        })
    }
    fn attach(&self, id: &str) -> Option<Vec<String>> {
        Some(vec!["claude".into(), "attach".into(), id.into()])
    }
}
