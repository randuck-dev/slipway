//! What the keys of the list do on each kind of row (spec T-6, SB table 4.8).
use super::app::App;
use super::input::Action;
use super::modal::{CleanupDialog, HarnessFor, Modal, PickFor, Purpose, Then};
use super::rows::{Kind, Row};
use super::sys;
use crate::model::{Call, CleanupPlan, Session};
use crate::notes;

/// A short text for a request's result: a string as it is, a list of strings joined.
pub fn summarize(v: &serde_json::Value, default: &str) -> String {
    match v {
        serde_json::Value::String(s) if !s.is_empty() => s.clone(),
        serde_json::Value::Array(a) => {
            let parts: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
            if parts.is_empty() {
                default.to_string()
            } else {
                parts.join("; ")
            }
        }
        serde_json::Value::Object(o) => {
            let text = ["message", "text"]
                .iter()
                .find_map(|k| o.get(*k).and_then(|x| x.as_str()));
            text.unwrap_or(default).to_string()
        }
        _ => default.to_string(),
    }
}

/// Owner id for notes on a worktree row: its session, or the idle id (spec R-5).
fn notes_owner(owner: &Option<String>, path: &str) -> String {
    owner.clone().unwrap_or_else(|| notes::idle_id(path))
}

impl App {
    pub fn run_action(&mut self, a: Action) {
        match a {
            Action::Move(d) => self.move_cursor(d),
            Action::Top => self.cursor = 0,
            Action::Bottom => self.cursor = self.rows.len().saturating_sub(1),
            Action::Refresh => {
                self.call(Call::Refresh);
                self.refresh();
            }
            Action::Filter => self.filtering = true,
            Action::Help => self.modal = Some(Modal::Help),
            Action::Quit => self.quit = true,
            Action::NewSection => self.prompt(
                "New section",
                String::new(),
                Purpose::NewSection { then_move: None },
            ),
            other => {
                if let Some(row) = self.current() {
                    self.row_action(other, &row);
                }
            }
        }
    }

    fn move_cursor(&mut self, d: i32) {
        let last = self.rows.len().saturating_sub(1) as i64;
        self.cursor = (self.cursor as i64 + i64::from(d)).clamp(0, last) as usize;
    }

    fn prompt(&mut self, title: &str, value: String, purpose: Purpose) {
        self.modal = Some(Modal::Input {
            title: title.to_string(),
            value,
            purpose,
        });
    }

    fn row_action(&mut self, a: Action, row: &Row) {
        match a {
            Action::Enter => self.enter(row),
            Action::Fold => self.fold_left(row),
            Action::Unfold => {
                if let Some((key, true)) = row.fold() {
                    self.set_fold(key, false);
                }
            }
            Action::SideBySide => self.side_by_side(row),
            Action::NewWorktree { ask } => self.new_worktree(row, ask),
            Action::Start { ask } => self.start(row, ask),
            Action::OpenPr => self.open_pr(row),
            Action::CopyNotes => self.copy_notes(row),
            Action::SendNotes => self.send_notes(row),
            Action::MoveToSection => self.move_to_section(row),
            Action::Rename => self.rename(row),
            Action::Delete => self.delete(row),
            Action::Cleanup => self.cleanup(row),
            _ => {}
        }
    }

    pub fn set_fold(&mut self, key: &str, folded: bool) {
        if self
            .call(Call::Fold {
                key: key.to_string(),
                folded,
            })
            .is_some()
        {
            self.refresh();
        }
    }

    /// `←`: fold the row, or step up to what it hangs under (spec ALL-8).
    fn fold_left(&mut self, row: &Row) {
        if let Some((key, false)) = row.fold() {
            return self.set_fold(key, true);
        }
        let parent = row
            .parent
            .as_ref()
            .and_then(|p| self.rows.iter().position(|r| &r.key == p));
        if let Some(i) = parent {
            self.cursor = i;
        }
    }

    /// A session anywhere in the snapshot, by id.
    fn session_by_id(&self, id: &str) -> Option<Session> {
        let in_sections = self.snap.sections.iter().flat_map(|s| s.sessions.iter());
        let in_repos = self
            .snap
            .repos
            .iter()
            .flat_map(|r| r.sessions.iter().chain(r.untracked.iter()));
        in_sections.chain(in_repos).find(|s| s.id == id).cloned()
    }

    /// Show a real pane in the view (VW-2). False when there is no view (VW-9).
    fn view_pane(&mut self, pane: &str) -> bool {
        let Some(view) = self.view.as_mut() else {
            return false;
        };
        if let Err(e) = view.show_pane(pane) {
            self.warn(e);
        }
        true
    }

    /// The pane a request answered with (`{window, pane}`), shown in the view (VW-6).
    fn show_answer(&mut self, answer: Option<serde_json::Value>) {
        let pane = answer.and_then(|v| v.get("pane")?.as_str().map(str::to_string));
        if let Some(p) = pane {
            self.view_pane(&p);
        }
    }

    /// `⏎` on a session: in the view, else jump (spec J-1, VW-2, VW-5, VW-9).
    fn enter_session(&mut self, s: &Session) {
        if self.conn.remote {
            return self.warn("cannot jump: slipway is attached to a remote server");
        }
        if let Some(pane) = &s.pane
            && self.view_pane(pane)
        {
            return;
        }
        if s.pane.is_none()
            && s.background
            && let Some(view) = self.view.as_mut()
        {
            if let Err(e) = view.show_background(&s.harness, &s.id) {
                self.warn(e);
            }
            return;
        }
        self.call(Call::Jump {
            session: s.id.clone(),
            client: self.client.clone(),
        });
    }

    /// `⏎` (spec T-6): jump in, expand, or review.
    fn enter(&mut self, row: &Row) {
        let client = self.client.clone();
        match &row.kind {
            Kind::Session(s) => self.enter_session(s),
            Kind::Untracked(s) => match &s.pane {
                Some(_) if self.conn.remote => {
                    self.warn("cannot jump: slipway is attached to a remote server");
                }
                Some(pane) => {
                    if !self.view_pane(pane) {
                        self.call(Call::JumpPane {
                            pane: pane.clone(),
                            client,
                        });
                    }
                }
                None => self.warn("no pane to jump to"),
            },
            Kind::Worktree { wt, owner } => {
                let id = notes_owner(owner, &wt.path);
                self.open_review(&wt.path, &id);
            }
            Kind::Conversation { conv, .. } if conv.live.is_some() => {
                match self.session_by_id(&conv.id) {
                    Some(s) => self.enter_session(&s),
                    None => {
                        self.call(Call::Jump {
                            session: conv.id.clone(),
                            client,
                        });
                    }
                }
            }
            Kind::Conversation { conv, cwd } => {
                let call = Call::Resume {
                    harness: conv.harness.clone(),
                    id: conv.id.clone(),
                    cwd: cwd.clone(),
                    client,
                };
                let answer = self.call(call);
                self.show_answer(answer);
            }
            Kind::Older(_) => {}
            _ => {
                if let Some((key, folded)) = row.fold() {
                    self.set_fold(key, !folded);
                }
            }
        }
    }

    fn side_by_side(&mut self, row: &Row) {
        if let Some(path) = row.worktree_path() {
            let call = Call::SideBySide {
                worktree: path.to_string(),
                client: self.client.clone(),
            };
            self.call(call);
        }
    }

    fn new_worktree(&mut self, row: &Row, ask: bool) {
        match &row.repo {
            Some(repo) => {
                let purpose = Purpose::Branch {
                    repo: repo.clone(),
                    ask,
                };
                self.prompt("New worktree: branch name", String::new(), purpose);
            }
            None => self.warn("n: no repo here"),
        }
    }

    /// The branch is known (spec J-3): ask for the harness when wanted and several are installed.
    pub fn branch_chosen(&mut self, repo: String, branch: String, ask: bool) {
        self.harness_step(HarnessFor::NewWorktree { repo, branch }, ask);
    }

    fn harness_step(&mut self, what: HarnessFor, ask: bool) {
        let installed = self.snap.installed.clone();
        if ask && installed.len() > 1 {
            let mut items = installed;
            if let Some(i) = items.iter().position(|h| *h == self.snap.default_harness) {
                let d = items.remove(i);
                items.insert(0, d);
            }
            let title = "Harness".to_string();
            self.modal = Some(Modal::Pick {
                title,
                items,
                sel: 0,
                purpose: PickFor::Harness(what),
            });
        } else {
            let harness = if ask {
                installed.first().cloned()
            } else {
                None
            };
            self.with_harness(what, harness);
        }
    }

    pub fn with_harness(&mut self, what: HarnessFor, harness: Option<String>) {
        let client = self.client.clone();
        match what {
            HarnessFor::NewWorktree { repo, branch } => {
                self.info(format!("creating {branch} ..."));
                // The server opens the window in the client's tmux session and
                // switches there; the view then takes the pane and brings the client back.
                let answer = self.call(Call::NewWorktree {
                    repo,
                    branch,
                    harness,
                    client,
                });
                self.show_answer(answer);
            }
            HarnessFor::Start { worktree } => {
                let new_conversation = harness.is_some();
                self.call(Call::Start {
                    worktree,
                    harness,
                    new_conversation,
                    client,
                });
            }
        }
        self.refresh();
    }

    /// `c`/`C` on an idle worktree (spec J-4, ALL-8).
    fn start(&mut self, row: &Row, ask: bool) {
        let idle = matches!(
            &row.kind,
            Kind::Worktree { owner: None, .. } | Kind::AllWorktree { .. }
        );
        let (true, Some(path)) = (idle, row.worktree_path()) else {
            return;
        };
        self.harness_step(
            HarnessFor::Start {
                worktree: path.to_string(),
            },
            ask,
        );
    }

    fn open_pr(&mut self, row: &Row) {
        let Kind::Worktree { wt, .. } = &row.kind else {
            return;
        };
        match &wt.pr {
            Some(pr) => {
                if let Err(e) = sys::open_url(&pr.url) {
                    self.warn(e);
                }
            }
            None => self.warn("no PR for this worktree"),
        }
    }

    /// `y`: one worktree's notes to the clipboard, kept (spec R-7).
    fn copy_notes(&mut self, row: &Row) {
        let Kind::Worktree { wt, owner } = &row.kind else {
            return;
        };
        let call = Call::NotesMessage {
            owner: notes_owner(owner, &wt.path),
            worktree: Some(wt.path.clone()),
        };
        let Some(v) = self.call(call) else { return };
        let text = match &v {
            serde_json::Value::String(s) if !s.is_empty() => s.clone(),
            serde_json::Value::Object(_) => summarize(&v, ""),
            _ => String::new(),
        };
        if text.is_empty() {
            return self.warn("no notes on this worktree");
        }
        match sys::copy(&text) {
            Ok(()) => self.info("notes copied"),
            Err(e) => self.warn(e),
        }
    }

    /// `s` (spec R-7): send; when the session isn't done, ask before forcing.
    fn send_notes(&mut self, row: &Row) {
        let Kind::Session(s) = &row.kind else { return };
        match self.conn.request(Call::SendNotes {
            session: s.id.clone(),
            force: false,
        }) {
            Ok(_) => {
                self.info("notes sent");
                self.refresh();
            }
            Err(e) if e.contains("session is") => {
                let text = format!("{e}. Send anyway?");
                self.modal = Some(Modal::Confirm {
                    text,
                    then: Then::ForceSend(s.id.clone()),
                });
            }
            Err(e) => self.warn(e),
        }
    }

    fn move_to_section(&mut self, row: &Row) {
        let Kind::Session(s) = &row.kind else {
            return self.warn("m: only on a session");
        };
        let mut items: Vec<String> = self.snap.sections.iter().map(|x| x.name.clone()).collect();
        items.push("new section…".into());
        items.push("no section".into());
        let purpose = PickFor::MoveSection {
            session: s.id.clone(),
        };
        self.modal = Some(Modal::Pick {
            title: "Move to section".into(),
            items,
            sel: 0,
            purpose,
        });
    }

    fn rename(&mut self, row: &Row) {
        if let Kind::Section { name, .. } = &row.kind {
            self.prompt(
                "Rename section",
                name.clone(),
                Purpose::Rename { from: name.clone() },
            );
        }
    }

    fn delete(&mut self, row: &Row) {
        if let Kind::Section { name, .. } = &row.kind {
            let text = format!("Delete section \"{name}\"? Its sessions go back to their repos.");
            self.modal = Some(Modal::Confirm {
                text,
                then: Then::DeleteSection(name.clone()),
            });
        }
    }

    /// `X` (spec C-1): ask the server what can go, then confirm in a dialog.
    fn cleanup(&mut self, row: &Row) {
        let (session, worktree) = match &row.kind {
            Kind::Session(s) => (Some(s.id.clone()), None),
            Kind::Worktree { wt, owner: None } => (None, Some(wt.path.clone())),
            _ => return,
        };
        let Some(v) = self.call(Call::CleanupPlan {
            session: session.clone(),
            worktree,
            repo: None,
        }) else {
            return;
        };
        match serde_json::from_value::<CleanupPlan>(v) {
            Ok(plan) => match plan.nothing.clone() {
                Some(text) => self.info(text),
                None => self.modal = Some(Modal::Cleanup(CleanupDialog::new(plan, session))),
            },
            Err(e) => self.warn(format!("bad cleanup plan from the server: {e}")),
        }
    }

    /// A note from the review's prompt (spec R-4).
    pub fn store_note(&mut self, file: String, start: u32, end: u32, text: String) {
        let Some((owner, worktree)) = self
            .review
            .as_ref()
            .map(|r| (r.owner.clone(), r.worktree.clone()))
        else {
            return;
        };
        let Some(owner) = owner else {
            return self.warn("no owner for notes");
        };
        let call = Call::AddNote {
            owner,
            worktree: worktree.clone(),
            file: file.clone(),
            start,
            end,
            text: text.clone(),
        };
        if self.call(call).is_some()
            && let Some(r) = self.review.as_mut()
        {
            r.push_note(notes::Note {
                worktree,
                file,
                start,
                end,
                text,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rows::fixtures::snapshot;
    use super::*;
    use crate::client::testing::fake;
    use crate::model::CleanupItem;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<Call>>>;

    /// An app on a fake server that logs every call and answers with the snapshot fixture.
    fn app(
        extra: impl Fn(&Call) -> Option<Result<serde_json::Value, String>> + Send + 'static,
    ) -> (App, Log) {
        let log: Log = Arc::default();
        let seen = log.clone();
        let (conn, _ev) = fake(move |call| {
            seen.lock().expect("log").push(call.clone());
            if let Some(r) = extra(&call) {
                return r;
            }
            match call {
                Call::Snapshot => Ok(serde_json::to_value(snapshot()).expect("json")),
                _ => Ok(json!(null)),
            }
        });
        let mut app = App::new(conn, Some("/dev/ttys001".into()));
        app.refresh();
        (app, log)
    }

    fn press(app: &mut App, c: char) {
        app.on_key(KeyEvent::from(KeyCode::Char(c)));
    }

    fn goto(app: &mut App, key: &str) {
        app.cursor = app.rows.iter().position(|r| r.key == key).expect("row");
    }

    fn calls(log: &Log) -> Vec<Call> {
        log.lock().expect("log").clone()
    }

    #[test]
    fn enter_on_a_session_jumps_with_the_tmux_client() {
        let (mut app, log) = app(|_| None);
        goto(&mut app, "session:s1");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let want = Call::Jump {
            session: "s1".into(),
            client: Some("/dev/ttys001".into()),
        };
        assert!(calls(&log).contains(&want));
    }

    #[test]
    fn enter_on_a_header_folds_through_the_server() {
        let (mut app, log) = app(|_| None);
        goto(&mut app, "repo:/r/app");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(calls(&log).contains(&Call::Fold {
            key: "repo:/r/app".into(),
            folded: true
        }));
    }

    #[test]
    fn n_asks_for_a_branch_then_creates_the_worktree() {
        let (mut app, log) = app(|_| None);
        goto(&mut app, "session:s1");
        press(&mut app, 'n');
        for c in "feat".chars() {
            press(&mut app, c);
        }
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let want = Call::NewWorktree {
            repo: "/r/app".into(),
            branch: "feat".into(),
            harness: None,
            client: Some("/dev/ttys001".into()),
        };
        assert!(calls(&log).contains(&want));
        assert!(app.modal.is_none());
    }

    #[test]
    fn s_on_a_working_session_asks_before_forcing() {
        let (mut app, log) = app(|c| match c {
            Call::SendNotes { force: false, .. } => Some(Err("session is working".into())),
            _ => None,
        });
        goto(&mut app, "session:s2");
        press(&mut app, 's');
        assert!(matches!(app.modal, Some(Modal::Confirm { .. })));
        press(&mut app, 'y');
        assert!(calls(&log).contains(&Call::SendNotes {
            session: "s2".into(),
            force: true
        }));
    }

    #[test]
    fn x_shows_the_plan_and_runs_the_chosen_cleanup() {
        let plan = crate::model::CleanupPlan {
            items: vec![CleanupItem {
                worktree: "/w/app.login".into(),
                how: crate::model::How::Own,
                removable: true,
                reason: "merged".into(),
            }],
            can_close_session: true,
            nothing: None,
        };
        let (mut app, log) = app(move |c| match c {
            Call::CleanupPlan { .. } => Some(Ok(serde_json::to_value(&plan).expect("json"))),
            _ => None,
        });
        goto(&mut app, "session:s1");
        press(&mut app, 'X');
        assert!(matches!(app.modal, Some(Modal::Cleanup(_))));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let want = Call::CleanupRun {
            session: Some("s1".into()),
            worktrees: vec!["/w/app.login".into()],
            close_session: true,
        };
        assert!(calls(&log).contains(&want));
    }

    #[test]
    fn m_offers_sections_new_and_none() {
        let (mut app, log) = app(|_| None);
        goto(&mut app, "session:s1");
        press(&mut app, 'm');
        let Some(Modal::Pick { items, .. }) = &app.modal else {
            panic!("no picker")
        };
        assert_eq!(items, &["Focus", "new section…", "no section"]);
        press(&mut app, 'j');
        press(&mut app, 'j');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(calls(&log).contains(&Call::SectionMove {
            session: "s1".into(),
            section: None
        }));
    }

    #[test]
    fn request_errors_go_to_the_status_line() {
        let (mut app, _log) =
            app(|c| matches!(c, Call::Jump { .. }).then(|| Err("no pane".to_string())));
        goto(&mut app, "session:s1");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(
            app.status.as_ref().map(|s| s.text.as_str()),
            Some("no pane")
        );
        assert!(!app.quit);
    }

    #[test]
    fn refresh_keeps_the_cursor_on_its_row() {
        let (mut app, _log) = app(|_| None);
        goto(&mut app, "session:s2");
        app.refresh();
        assert_eq!(app.rows[app.cursor].key, "session:s2");
    }

    #[test]
    fn filter_narrows_rows_and_esc_clears_it() {
        let (mut app, _log) = app(|_| None);
        press(&mut app, '/');
        for c in "refac".chars() {
            press(&mut app, c);
        }
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(app.rows.len(), 3);
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.rows.len() > 3);
    }

    #[test]
    fn summaries_read_strings_lists_and_objects() {
        assert_eq!(summarize(&json!("done"), "x"), "done");
        assert_eq!(summarize(&json!(["a", "b"]), "x"), "a; b");
        assert_eq!(summarize(&json!({"message": "m"}), "x"), "m");
        assert_eq!(summarize(&json!(null), "x"), "x");
    }
}
