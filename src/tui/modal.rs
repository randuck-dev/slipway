//! Dialogs on top of the list: text prompts, pickers, confirmations, the
//! cleanup plan (spec T-6, CL-5, CL-6) and the help.
use super::app::App;
use super::input::edit_text;
use crate::model::{Call, CleanupPlan};
use crossterm::event::{KeyCode, KeyEvent};

/// What a text prompt is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    Branch { repo: String, ask: bool },
    Note { file: String, start: u32, end: u32 },
    NewSection { then_move: Option<String> },
    Rename { from: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum HarnessFor {
    NewWorktree { repo: String, branch: String },
    Start { worktree: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum PickFor {
    Harness(HarnessFor),
    MoveSection { session: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Then {
    DeleteSection(String),
    ForceSend(String),
}

/// The cleanup dialog (spec C-1, CL-5): the plan, which worktrees to remove,
/// and whether to close the session as well.
#[derive(Debug, Clone, PartialEq)]
pub struct CleanupDialog {
    pub plan: CleanupPlan,
    pub session: Option<String>,
    pub selected: Vec<bool>,
    pub sel: usize,
    pub close: bool,
}

impl CleanupDialog {
    pub fn new(plan: CleanupPlan, session: Option<String>) -> Self {
        let selected = plan.items.iter().map(|i| i.removable).collect();
        let close = session.is_some() && plan.can_close_session;
        CleanupDialog {
            plan,
            session,
            selected,
            sel: 0,
            close,
        }
    }

    /// The worktrees that will be removed.
    pub fn chosen(&self) -> Vec<String> {
        let items = self.plan.items.iter().zip(&self.selected);
        items
            .filter(|(i, on)| **on && i.removable)
            .map(|(i, _)| i.worktree.clone())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    Input {
        title: String,
        value: String,
        purpose: Purpose,
    },
    Confirm {
        text: String,
        then: Then,
    },
    Pick {
        title: String,
        items: Vec<String>,
        sel: usize,
        purpose: PickFor,
    },
    Cleanup(CleanupDialog),
    Help,
}

impl App {
    pub fn modal_key(&mut self, k: KeyEvent) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        match modal {
            Modal::Input {
                title,
                mut value,
                purpose,
            } => match k.code {
                KeyCode::Esc => {}
                KeyCode::Enter => self.submit_input(&value, purpose),
                _ => {
                    edit_text(&mut value, k);
                    self.modal = Some(Modal::Input {
                        title,
                        value,
                        purpose,
                    });
                }
            },
            Modal::Confirm { text, then } => match k.code {
                KeyCode::Char('y') | KeyCode::Enter => self.confirmed(then),
                KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => {}
                _ => self.modal = Some(Modal::Confirm { text, then }),
            },
            Modal::Pick {
                title,
                items,
                mut sel,
                purpose,
            } => match k.code {
                KeyCode::Esc | KeyCode::Char('q') => {}
                KeyCode::Enter => self.picked(sel, &items, purpose),
                code => {
                    match code {
                        KeyCode::Down | KeyCode::Char('j') => {
                            sel = (sel + 1).min(items.len().saturating_sub(1))
                        }
                        KeyCode::Up | KeyCode::Char('k') => sel = sel.saturating_sub(1),
                        _ => {}
                    }
                    self.modal = Some(Modal::Pick {
                        title,
                        items,
                        sel,
                        purpose,
                    });
                }
            },
            Modal::Cleanup(d) => self.cleanup_key(d, k),
            Modal::Help => {
                if !matches!(
                    k.code,
                    KeyCode::Esc | KeyCode::Char('q' | '?') | KeyCode::Enter
                ) {
                    self.modal = Some(Modal::Help);
                }
            }
        }
    }

    fn cleanup_key(&mut self, mut d: CleanupDialog, k: KeyEvent) {
        match k.code {
            KeyCode::Esc | KeyCode::Char('n' | 'q') => return,
            KeyCode::Enter | KeyCode::Char('y') => return self.run_cleanup(&d),
            KeyCode::Down | KeyCode::Char('j') => {
                d.sel = (d.sel + 1).min(d.plan.items.len().saturating_sub(1))
            }
            KeyCode::Up | KeyCode::Char('k') => d.sel = d.sel.saturating_sub(1),
            KeyCode::Char(' ') => {
                if let (Some(on), Some(item)) = (d.selected.get_mut(d.sel), d.plan.items.get(d.sel))
                {
                    *on = item.removable && !*on;
                }
            }
            KeyCode::Char('c') if d.session.is_some() && d.plan.can_close_session => {
                d.close = !d.close
            }
            _ => {}
        }
        self.modal = Some(Modal::Cleanup(d));
    }

    fn run_cleanup(&mut self, d: &CleanupDialog) {
        let worktrees = d.chosen();
        if worktrees.is_empty() && !d.close {
            self.warn("nothing selected to clean up");
            return;
        }
        let call = Call::CleanupRun {
            session: d.session.clone(),
            worktrees,
            close_session: d.close,
        };
        if let Some(v) = self.call(call) {
            let text = super::actions::summarize(&v, "cleaned up");
            self.info(text);
        }
        self.refresh();
    }

    fn submit_input(&mut self, value: &str, purpose: Purpose) {
        let text = value.trim().to_string();
        if text.is_empty() {
            return;
        }
        match purpose {
            Purpose::Branch { repo, ask } => self.branch_chosen(repo, text, ask),
            Purpose::Note { file, start, end } => self.store_note(file, start, end, text),
            Purpose::NewSection { then_move } => {
                if self.call(Call::SectionNew { name: text.clone() }).is_some() {
                    if let Some(session) = then_move {
                        self.call(Call::SectionMove {
                            session,
                            section: Some(text),
                        });
                    }
                    self.refresh();
                }
            }
            Purpose::Rename { from } => {
                if self.call(Call::SectionRename { from, to: text }).is_some() {
                    self.refresh();
                }
            }
        }
    }

    fn confirmed(&mut self, then: Then) {
        match then {
            Then::DeleteSection(name) => {
                if self.call(Call::SectionDelete { name }).is_some() {
                    self.refresh();
                }
            }
            Then::ForceSend(session) => {
                if self
                    .call(Call::SendNotes {
                        session,
                        force: true,
                    })
                    .is_some()
                {
                    self.info("notes sent");
                    self.refresh();
                }
            }
        }
    }

    fn picked(&mut self, sel: usize, items: &[String], purpose: PickFor) {
        match purpose {
            PickFor::Harness(h) => {
                let Some(harness) = items.get(sel).cloned() else {
                    return;
                };
                self.with_harness(h, Some(harness));
            }
            PickFor::MoveSection { session } => {
                let sections = self.snap.sections.len();
                match sel {
                    i if i < sections => {
                        let name = self.snap.sections[i].name.clone();
                        self.call(Call::SectionMove {
                            session,
                            section: Some(name),
                        });
                        self.refresh();
                    }
                    i if i == sections => {
                        let purpose = Purpose::NewSection {
                            then_move: Some(session),
                        };
                        self.modal = Some(Modal::Input {
                            title: "New section".into(),
                            value: String::new(),
                            purpose,
                        });
                    }
                    _ => {
                        self.call(Call::SectionMove {
                            session,
                            section: None,
                        });
                        self.refresh();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CleanupItem, How};

    fn plan() -> CleanupPlan {
        let item = |w: &str, removable: bool| CleanupItem {
            worktree: w.into(),
            how: How::Own,
            removable,
            reason: "x".into(),
        };
        CleanupPlan {
            items: vec![item("/a", true), item("/b", false)],
            can_close_session: true,
            nothing: None,
        }
    }

    #[test]
    fn cleanup_dialog_selects_removable_worktrees_only() {
        let mut d = CleanupDialog::new(plan(), Some("s1".into()));
        assert!(d.close);
        assert_eq!(d.chosen(), vec!["/a".to_string()]);
        d.selected[1] = true;
        assert_eq!(
            d.chosen(),
            vec!["/a".to_string()],
            "a kept worktree is never removed"
        );
        let idle = CleanupDialog::new(plan(), None);
        assert!(!idle.close);
    }
}
