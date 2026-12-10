//! Pi adapter.
use super::{Conversation, Harness};
use crate::history::{clean, file_meta, untitled};
use std::path::{Path, PathBuf};

pub struct Pi;

/// The text of a Pi user message: a string, or the text parts of a list.
fn message_text(content: &serde_json::Value) -> Option<String> {
    if let Some(s) = content.as_str() {
        return Some(s.to_owned());
    }
    let parts: Vec<&str> = content
        .as_array()?
        .iter()
        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl Harness for Pi {
    fn name(&self) -> &'static str {
        "pi"
    }
    fn executable(&self) -> &'static str {
        "pi"
    }
    fn is_process(&self, comm: &str) -> bool {
        comm == "pi"
    }
    fn start(&self, name: &str) -> Vec<String> {
        vec!["pi".into(), "-n".into(), name.into()]
    }
    fn continue_cmd(&self) -> Vec<String> {
        vec!["pi".into(), "--continue".into()]
    }
    fn resume(&self, id: &str) -> Vec<String> {
        vec!["pi".into(), "--session".into(), id.into()]
    }
    /// Pi's ids start with the time, so the first characters collide.
    fn short_id(&self, id: &str) -> String {
        let n = id.chars().count();
        id.chars().skip(n.saturating_sub(6)).collect()
    }
    fn history_root(&self, home: &Path) -> Option<PathBuf> {
        Some(home.join(".pi/agent/sessions"))
    }
    fn read_conversation(&self, file: &Path) -> Option<Conversation> {
        let (text, modified) = file_meta(file)?;
        let id = file.file_stem()?.to_string_lossy().into_owned();
        let (mut cwd, mut name, mut first_user) = (String::new(), None, None);
        for (i, line) in text.lines().enumerate() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let kind = v.get("type").and_then(|t| t.as_str());
            if i == 0 && kind == Some("session") {
                cwd = v
                    .get("cwd")
                    .and_then(|c| c.as_str())
                    .unwrap_or_default()
                    .to_owned();
            }
            match kind {
                Some("session_info") => {
                    if let Some(n) = v
                        .get("name")
                        .and_then(|n| n.as_str())
                        .filter(|n| !n.is_empty())
                    {
                        name = Some(n.to_owned());
                    }
                }
                Some("message") if first_user.is_none() => {
                    let m = v.get("message");
                    if m.and_then(|m| m.get("role")).and_then(|r| r.as_str()) == Some("user") {
                        first_user = m.and_then(|m| m.get("content")).and_then(message_text);
                    }
                }
                _ => {}
            }
        }
        let title = name
            .or(first_user)
            .map(|t| clean(&t))
            .unwrap_or_else(|| untitled(&self.short_id(&id)));
        Some(Conversation {
            harness: "pi".into(),
            id,
            cwd,
            title,
            file: file.to_string_lossy().into_owned(),
            modified,
        })
    }
}
