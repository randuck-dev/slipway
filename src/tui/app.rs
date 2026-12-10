//! The TUI's state and its event loop (spec T-1, T-7, A-5).
use super::input::{edit_text, map_key};
use super::modal::Modal;
use super::review::{Action as ReviewAction, ReviewState};
use super::rows::{self, Row};
use super::view::View;
use super::{render, sys};
use crate::client::Conn;
use crate::model::{Call, Review, Snapshot};
use crate::paths;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::DefaultTerminal;
use ratatui::widgets::ListState;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

/// A line for the status bar: info, or an error shown in red.
pub struct Status {
    pub text: String,
    pub error: bool,
}

pub struct App {
    pub conn: Conn,
    /// tmux client name passed to actions that jump or open windows.
    pub client: Option<String>,
    pub snap: Snapshot,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub list: ListState,
    pub filter: String,
    pub filtering: bool,
    pub status: Option<Status>,
    pub modal: Option<Modal>,
    pub review: Option<ReviewState>,
    /// The session view next to the sidebar; None where ⏎ jumps instead (VW-9).
    pub view: Option<View>,
    pub tick: usize,
    pub now: i64,
    pub quit: bool,
}

impl App {
    pub fn new(conn: Conn, client: Option<String>) -> App {
        App {
            conn,
            client,
            snap: Snapshot::default(),
            rows: Vec::new(),
            cursor: 0,
            list: ListState::default(),
            filter: String::new(),
            filtering: false,
            status: None,
            modal: None,
            review: None,
            view: None,
            tick: 0,
            now: paths::now(),
            quit: false,
        }
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            error: false,
        });
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            error: true,
        });
    }

    /// Run a request; an error goes to the status line (never a crash).
    pub fn call(&mut self, call: Call) -> Option<serde_json::Value> {
        match self.conn.request(call) {
            Ok(v) => Some(v),
            Err(e) => {
                self.warn(e);
                None
            }
        }
    }

    /// Fetch a fresh snapshot and rebuild the rows, keeping the cursor on its row (spec T-7).
    pub fn refresh(&mut self) {
        let Some(v) = self.call(Call::Snapshot) else {
            return;
        };
        match serde_json::from_value::<Snapshot>(v) {
            Ok(s) => {
                self.snap = s;
                self.rebuild_rows();
            }
            Err(e) => self.warn(format!("bad snapshot from the server: {e}")),
        }
    }

    pub fn rebuild_rows(&mut self) {
        let anchor = self
            .rows
            .get(self.cursor)
            .map(|r| (r.key.clone(), r.parent.clone()));
        self.rows = rows::build(&self.snap, &self.filter);
        self.cursor = rows::locate(&self.rows, anchor.as_ref(), self.cursor);
    }

    pub fn current(&self) -> Option<Row> {
        self.rows.get(self.cursor).cloned()
    }

    /// Whether something on screen moves (spinners), so the loop redraws fast.
    pub fn animating(&self) -> bool {
        let working = |s: &crate::model::Session| s.state == crate::model::State::Working;
        self.snap
            .sections
            .iter()
            .any(|s| s.sessions.iter().any(working))
            || self
                .snap
                .repos
                .iter()
                .any(|r| r.sessions.iter().any(working))
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        if k.kind != KeyEventKind::Press {
            return;
        }
        self.status = None;
        if self.modal.is_some() {
            self.modal_key(k);
        } else if self.review.is_some() {
            self.review_key(k);
        } else if self.filtering {
            self.filter_key(k);
        } else if k.code == KeyCode::Esc && !self.filter.is_empty() {
            self.filter.clear();
            self.rebuild_rows();
        } else if let Some(a) = map_key(k) {
            self.run_action(a);
        }
    }

    fn filter_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Esc => {
                self.filter.clear();
                self.filtering = false;
            }
            KeyCode::Enter => self.filtering = false,
            _ => {
                let mut text = std::mem::take(&mut self.filter);
                edit_text(&mut text, k);
                self.filter = text;
            }
        }
        self.rebuild_rows();
    }

    fn review_key(&mut self, k: KeyEvent) {
        let Some(st) = self.review.as_mut() else {
            return;
        };
        match st.key(k) {
            ReviewAction::None => {}
            ReviewAction::Back => {
                self.review = None;
                if let Some(v) = &self.view {
                    v.zoom_sidebar(false);
                }
            }
            ReviewAction::Reload => self.reload_review(),
            ReviewAction::AddNote { file, start, end } => {
                let title = if start == end {
                    format!("Note on {file}:{start}")
                } else {
                    format!("Note on {file}:{start}-{end}")
                };
                let purpose = super::modal::Purpose::Note { file, start, end };
                self.modal = Some(Modal::Input {
                    title,
                    value: String::new(),
                    purpose,
                });
            }
            ReviewAction::Edit { file, line } => self.edit_file(&file, line),
            ReviewAction::Warn(t) => self.warn(t),
        }
    }

    fn edit_file(&mut self, file: &str, line: u32) {
        if self.conn.remote {
            return self.warn("opening files needs a local server");
        }
        let Some(wt) = self.review.as_ref().map(|r| r.worktree.clone()) else {
            return;
        };
        if let Err(e) = sys::open_editor(&wt, file, line) {
            self.warn(e);
        }
    }

    /// Ask for a review and parse it (spec R-1).
    pub fn fetch_review(&mut self, worktree: &str, owner: &str) -> Option<ReviewState> {
        let v = self.call(Call::Review {
            worktree: worktree.to_string(),
            owner: Some(owner.to_string()),
        })?;
        let parsed = serde_json::from_value::<Review>(v)
            .map_err(|e| format!("bad review from the server: {e}"))
            .and_then(|r| ReviewState::new(r, Some(owner.to_string())));
        match parsed {
            Ok(st) => Some(st),
            Err(e) => {
                self.warn(e);
                None
            }
        }
    }

    pub fn open_review(&mut self, worktree: &str, owner: &str) {
        if let Some(st) = self.fetch_review(worktree, owner) {
            self.review = Some(st);
            if let Some(v) = &self.view {
                v.zoom_sidebar(true);
            }
        }
    }

    fn reload_review(&mut self) {
        let Some((wt, owner)) = self
            .review
            .as_ref()
            .map(|r| (r.worktree.clone(), r.owner.clone().unwrap_or_default()))
        else {
            return;
        };
        if let Some(fresh) = self.fetch_review(&wt, &owner) {
            if let Some(st) = self.review.as_mut() {
                st.reload(fresh);
            }
            self.info("review reloaded");
        }
    }

    /// Everything the server has pushed since last time: one answer for any burst.
    fn drain_events(&mut self) -> Result<bool, String> {
        let mut changed = false;
        loop {
            match self.conn.events.try_recv() {
                Ok(_) => changed = true,
                Err(TryRecvError::Empty) => return Ok(changed),
                Err(TryRecvError::Disconnected) => {
                    return Err("connection to the server lost".to_string());
                }
            }
        }
    }
}

/// The view checks its panes every this many loop turns (about a second).
const VIEW_EVERY: usize = 5;

/// Draw, read keys, refetch on events, until quit or the connection is lost.
pub fn run_loop(app: &mut App, term: &mut DefaultTerminal) -> Result<(), String> {
    app.call(Call::Subscribe);
    app.refresh();
    let mut dirty = true;
    let mut last_second = 0;
    loop {
        app.now = paths::now();
        if dirty || app.animating() || app.now != last_second {
            term.draw(|f| render::draw(f, app))
                .map_err(|e| e.to_string())?;
            dirty = false;
            last_second = app.now;
        }
        let wait = if app.animating() { 100 } else { 200 };
        if event::poll(Duration::from_millis(wait)).map_err(|e| e.to_string())? {
            if let Event::Key(k) = event::read().map_err(|e| e.to_string())? {
                app.on_key(k);
            }
            dirty = true;
        }
        app.tick = app.tick.wrapping_add(1);
        if app.tick.is_multiple_of(VIEW_EVERY) && app.view.as_mut().is_some_and(View::tick) {
            dirty = true;
        }
        if app.drain_events()? {
            app.refresh();
            dirty = true;
        }
        if app.quit {
            return Ok(());
        }
    }
}
