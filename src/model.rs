//! The model the server keeps and the client shows (spec T-1 … T-4), and the
//! wire protocol between them (spec A-2): one JSON object per line.
//!
//! Client → server: `Request`. Server → client: `Response` (same `id`) and,
//! after `subscribe`, `Event`s that only say what changed (no data); the
//! client then asks for a new `snapshot`.
use serde::{Deserialize, Serialize};

/// Session state shown in the TUI. `Untracked`: a harness process in a pane
/// that no session reports (◇, V2-19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Input,
    Done,
    Working,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pr {
    pub number: u64,
    pub url: String,
    /// merged, closed, draft, approved, changes_requested, in_review (T-5)
    pub kind: String,
    /// passing, failing, pending, none (T-5)
    pub ci: String,
}

/// How a session knows a worktree (V2-14): its own, edited or only seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Own,
    Edited,
    Seen,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: String,
    /// Folder name.
    pub name: String,
    pub branch: Option<String>,
    pub how: How,
    /// SB-32
    pub changes: bool,
    pub pr: Option<Pr>,
    /// Pending notes on this worktree (for its session, or its idle id).
    pub notes: usize,
    /// Idle worktrees (SB-42): time of the most recent conversation, and its harness.
    pub last_chat: Option<i64>,
    pub last_harness: Option<String>,
    /// Its work is in the target: PR merged with all its commits, or branch
    /// contained in the target (C-2's verdict, computed with the change checks).
    #[serde(default)]
    pub landed: bool,
    /// Lines added and removed against its review base (G-7); None until known.
    #[serde(default)]
    pub added: Option<u32>,
    #[serde(default)]
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub harness: String,
    pub state: State,
    pub title: String,
    /// Unix seconds the state began.
    pub since: i64,
    pub cwd: String,
    /// Real tmux pane id (%N), if any.
    pub pane: Option<String>,
    /// A background session (no pane; attach through the harness).
    pub background: bool,
    /// Repo (main checkout folder name) the session is in, for rows in sections.
    pub repo: Option<String>,
    /// Own worktree first (when it has changes, notes or a PR), then touched
    /// worktrees with changes or notes (SB-30, SB-31).
    pub worktrees: Vec<Worktree>,
    /// Its worktrees are shown (T-9); collapsed by default.
    #[serde(default)]
    pub expanded: bool,
    /// Why it waits (`input`): the harness's message, e.g. the permission it asks for (G-7).
    #[serde(default)]
    pub detail: String,
    /// The last prompt it was given (G-7).
    #[serde(default)]
    pub last_prompt: String,
    /// Branch of its own worktree, also when that worktree has no changes (G-7).
    #[serde(default)]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub folded: bool,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    /// Main checkout folder name; "<folder> (not a repo)" / "(folder removed)" (SB-14).
    pub name: String,
    /// Main checkout path, None when not a repo.
    pub root: Option<String>,
    pub folded: bool,
    pub sessions: Vec<Session>,
    /// Untracked panes (state Untracked), SB-40/SB-41.
    pub untracked: Vec<Session>,
    /// Idle worktrees, most recent conversation first (SB-40, SB-42).
    pub idle: Vec<Worktree>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub harness: String,
    pub id: String,
    pub title: String,
    pub modified: i64,
    /// State when live (ALL-3).
    pub live: Option<State>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryWorktree {
    pub path: String,
    pub name: String,
    pub live: bool,
    pub folded: bool,
    /// At most ten (ALL-5).
    pub conversations: Vec<Conversation>,
    /// "… N older"
    pub older: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryRepo {
    pub name: String,
    pub root: String,
    pub live: bool,
    pub folded: bool,
    pub worktrees: Vec<HistoryWorktree>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub generated: i64,
    pub default_harness: String,
    /// Harnesses whose executable is on the server's PATH (V2-23).
    pub installed: Vec<String>,
    pub sections: Vec<Section>,
    pub repos: Vec<Repo>,
    /// All sessions (ALL-*): None while collapsed (nothing scanned, ALL-2).
    pub all_sessions: Option<Vec<HistoryRepo>>,
    pub all_sessions_folded: bool,
    /// One-off messages for the user (P-5: a missing tool, once).
    pub messages: Vec<String>,
}

/// Client → server. `id` is echoed in the response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

/// Everything a client can ask. Owner ids for notes: a session id, or
/// `notes::idle_id(worktree)` for an idle worktree (R-5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
///
/// `client`: the TUI's tmux client name (`#{client_name}`). Actions that
/// open or jump to a window switch that client; new windows go into its
/// tmux session. None: open in the background only.
pub enum Call {
    Snapshot,
    /// Start streaming `Event`s on this connection; polling runs while any client is subscribed (A-5).
    Subscribe,
    Refresh,
    /// Fold or unfold a row: "section:<name>", "repo:<root or name>", "all", "all:<root>", "all:<root>:<worktree>".
    Fold {
        key: String,
        folded: bool,
    },
    /// J-1, J-2
    Jump {
        session: String,
        client: Option<String>,
    },
    JumpPane {
        pane: String,
        client: Option<String>,
    },
    /// J-5
    Resume {
        harness: String,
        id: String,
        cwd: String,
        client: Option<String>,
    },
    /// J-4 (continue) and C: harness None = the worktree's last harness, else the default.
    Start {
        worktree: String,
        harness: Option<String>,
        new_conversation: bool,
        client: Option<String>,
    },
    /// J-3
    NewWorktree {
        repo: String,
        branch: String,
        harness: Option<String>,
        client: Option<String>,
    },
    /// R-1: returns `Review`.
    Review {
        worktree: String,
        owner: Option<String>,
    },
    /// R-1 `e`: open `file` (relative to the worktree) at `line` in `$EDITOR`
    /// (else nvim) in a new tmux window of the client's session, and jump there.
    OpenFile {
        worktree: String,
        file: String,
        line: u32,
        client: Option<String>,
    },
    /// R-3
    SideBySide {
        worktree: String,
        client: Option<String>,
    },
    /// R-4
    AddNote {
        owner: String,
        worktree: String,
        file: String,
        start: u32,
        end: u32,
        text: String,
    },
    Notes {
        owner: String,
    },
    /// R-6 text for one worktree (y; the client copies it) or all (None).
    NotesMessage {
        owner: String,
        worktree: Option<String>,
    },
    /// R-7: `force` sends although the session isn't done.
    SendNotes {
        session: String,
        force: bool,
    },
    /// C-1: returns `CleanupPlan`. Exactly one of session / worktree / repo.
    CleanupPlan {
        session: Option<String>,
        worktree: Option<String>,
        /// Every landed worktree of this repo (root path) at once.
        #[serde(default)]
        repo: Option<String>,
    },
    /// C-3, C-4: remove the listed worktrees; close the session first when asked.
    CleanupRun {
        session: Option<String>,
        worktrees: Vec<String>,
        close_session: bool,
    },
    SectionNew {
        name: String,
    },
    SectionRename {
        from: String,
        to: String,
    },
    SectionDelete {
        name: String,
    },
    /// `section` None: back to its repo.
    SectionMove {
        session: String,
        section: Option<String>,
    },
    /// ST-1: returns `PaneScreen`, then `output` events for the pane.
    Watch {
        pane: String,
    },
    Unwatch {
        pane: String,
    },
    /// ST-3: `data` is base64.
    Keys {
        pane: String,
        data: String,
    },
    /// ST-6: scroll the pane's own history; `lines` < 0 goes back.
    Scroll {
        pane: String,
        lines: i32,
    },
    /// ST-4
    Resize {
        pane: String,
        cols: u16,
        rows: u16,
    },
    /// P-4
    Stats,
    /// A-6
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Pushed after `subscribe`. `what`: "sessions", "worktrees", "prs", "history", "notes", "sections".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub event: String,
    pub what: Vec<String>,
    /// `output` and `closed` events (ST-1, ST-5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// `output`: base64 bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

/// ST-1
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneScreen {
    pub pane: String,
    pub cols: u16,
    pub rows: u16,
    pub cursor_x: u16,
    pub cursor_y: u16,
    /// `capture-pane -e -p` output (with escape sequences).
    pub screen: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub worktree: String,
    pub base: String,
    pub target: Option<String>,
    /// Parsed with `diff::parse_diff`, as JSON (R-2 shape).
    pub files: serde_json::Value,
    /// Notes on this worktree for the owner asked about, if any.
    pub notes: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CleanupItem {
    pub worktree: String,
    pub how: How,
    pub removable: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CleanupPlan {
    pub items: Vec<CleanupItem>,
    /// The session has a pane (or background id) that can be closed (C-4, CL-5).
    pub can_close_session: bool,
    /// Text when there's nothing to do (CL-1).
    pub nothing: Option<String>,
}
