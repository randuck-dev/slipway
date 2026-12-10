//! Harness adapters (spec H-1 … H-5, V2-1 … V2-4). One module per harness;
//! no harness name appears outside `harness/` except the default "claude".
//! Adapters only describe: they return commands and parse files, they never
//! start a process.
pub mod claude;
pub mod pi;

use std::path::{Path, PathBuf};

/// A conversation found on disk (spec HI-1).
#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct Conversation {
    pub harness: String,
    pub id: String,
    pub cwd: String,
    pub title: String,
    pub file: String,
    pub modified: i64,
}

pub trait Harness: Sync {
    fn name(&self) -> &'static str;
    fn executable(&self) -> &'static str;
    /// Process names (`ps -o comm`, basename) that are this harness.
    fn is_process(&self, comm: &str) -> bool;
    fn start(&self, name: &str) -> Vec<String>;
    fn continue_cmd(&self) -> Vec<String>;
    fn resume(&self, id: &str) -> Vec<String>;
    fn short_id(&self, id: &str) -> String;
    /// Root folder of its history under `home`, if it has one.
    fn history_root(&self, home: &Path) -> Option<PathBuf>;
    /// Reads one history file into a conversation (None: empty or unreadable).
    fn read_conversation(&self, file: &Path) -> Option<Conversation>;
    /// Command that attaches a background session, if the harness has them.
    fn attach(&self, _id: &str) -> Option<Vec<String>> {
        None
    }
}

pub const DEFAULT: &str = "claude";

pub fn all() -> &'static [&'static dyn Harness] {
    &[&claude::Claude, &pi::Pi]
}

pub fn by_name(name: &str) -> Option<&'static dyn Harness> {
    all().iter().copied().find(|h| h.name() == name)
}
