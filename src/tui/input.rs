//! Keys of the main list (spec T-6) → actions.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Move(i32),
    Top,
    Bottom,
    /// `←` / `h`: fold, or go up one level.
    Fold,
    /// `→` / `l`: unfold.
    Unfold,
    Enter,
    SideBySide,
    /// `n` (ask: `N`, asks the harness).
    NewWorktree {
        ask: bool,
    },
    /// `c` (ask: `C`, a new conversation with a chosen harness).
    Start {
        ask: bool,
    },
    OpenPr,
    CopyNotes,
    SendNotes,
    MoveToSection,
    NewSection,
    Rename,
    Delete,
    Cleanup,
    Refresh,
    Filter,
    Help,
    Quit,
}

/// The action a key stands for in the list, if any.
pub fn map_key(k: KeyEvent) -> Option<Action> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    Some(match k.code {
        KeyCode::Char('c') if ctrl => Action::Quit,
        KeyCode::Char('d') if ctrl => Action::Move(10),
        KeyCode::Char('u') if ctrl => Action::Move(-10),
        KeyCode::Down | KeyCode::Char('j') => Action::Move(1),
        KeyCode::Up | KeyCode::Char('k') => Action::Move(-1),
        KeyCode::PageDown => Action::Move(10),
        KeyCode::PageUp => Action::Move(-10),
        KeyCode::Home | KeyCode::Char('g') => Action::Top,
        KeyCode::End | KeyCode::Char('G') => Action::Bottom,
        KeyCode::Left | KeyCode::Char('h') => Action::Fold,
        KeyCode::Right | KeyCode::Char('l') => Action::Unfold,
        KeyCode::Enter => Action::Enter,
        KeyCode::Char('v') => Action::SideBySide,
        KeyCode::Char('n') => Action::NewWorktree { ask: false },
        KeyCode::Char('N') => Action::NewWorktree { ask: true },
        KeyCode::Char('c') => Action::Start { ask: false },
        KeyCode::Char('C') => Action::Start { ask: true },
        KeyCode::Char('o') => Action::OpenPr,
        KeyCode::Char('y') => Action::CopyNotes,
        KeyCode::Char('s') => Action::SendNotes,
        KeyCode::Char('m') => Action::MoveToSection,
        KeyCode::Char('S') => Action::NewSection,
        KeyCode::Char('R') => Action::Rename,
        KeyCode::Char('d') => Action::Delete,
        KeyCode::Char('X') => Action::Cleanup,
        KeyCode::Char('r') => Action::Refresh,
        KeyCode::Char('/') => Action::Filter,
        KeyCode::Char('?') => Action::Help,
        KeyCode::Char('q') => Action::Quit,
        _ => return None,
    })
}

/// Editing a one-line text (the filter, prompts): the new text, or None for a key that isn't text editing.
pub fn edit_text(text: &mut String, k: KeyEvent) -> bool {
    match k.code {
        KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => text.clear(),
        KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => text.push(c),
        KeyCode::Backspace => {
            text.pop();
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(c: KeyCode) -> KeyEvent {
        KeyEvent::from(c)
    }

    #[test]
    fn keys_map_to_actions() {
        assert_eq!(map_key(press(KeyCode::Char('j'))), Some(Action::Move(1)));
        assert_eq!(map_key(press(KeyCode::Up)), Some(Action::Move(-1)));
        assert_eq!(
            map_key(press(KeyCode::Char('N'))),
            Some(Action::NewWorktree { ask: true })
        );
        assert_eq!(
            map_key(press(KeyCode::Char('C'))),
            Some(Action::Start { ask: true })
        );
        assert_eq!(map_key(press(KeyCode::Enter)), Some(Action::Enter));
        assert_eq!(map_key(press(KeyCode::Char('z'))), None);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(map_key(ctrl_c), Some(Action::Quit));
    }

    #[test]
    fn every_key_of_the_table_is_mapped() {
        for c in "jk hlvnNcCoysmSRdXr/?q".chars().filter(|c| *c != ' ') {
            assert!(map_key(press(KeyCode::Char(c))).is_some(), "{c}");
        }
    }

    #[test]
    fn text_editing() {
        let mut t = String::new();
        assert!(edit_text(&mut t, press(KeyCode::Char('a'))));
        assert!(edit_text(&mut t, press(KeyCode::Char('b'))));
        assert!(edit_text(&mut t, press(KeyCode::Backspace)));
        assert_eq!(t, "a");
        assert!(!edit_text(&mut t, press(KeyCode::Enter)));
    }
}
