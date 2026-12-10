//! The review screen (spec R-1, R-4, RV-3 … RV-5): files on the left, the
//! unified diff on the right, notes under their line.
use super::theme::*;
use crate::diff::{FileDiff, Line};
use crate::model::Review;
use crate::notes::Note;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line as Text, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

/// What the app should do after a key in the review.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Back,
    Reload,
    /// Ask for a note text, then store it (spec R-4); lines are on the new side.
    AddNote {
        file: String,
        start: u32,
        end: u32,
    },
    /// Open the file at this line in $EDITOR (spec R-1).
    Edit {
        file: String,
        line: u32,
    },
    Warn(String),
}

pub struct ReviewState {
    pub worktree: String,
    pub owner: Option<String>,
    pub base: String,
    pub files: Vec<FileDiff>,
    pub notes: Vec<Note>,
    pub file: usize,
    /// Index into the current file's flat line list.
    pub cursor: usize,
    /// Anchor of a range selection (V).
    pub visual: Option<usize>,
    /// First key of a two-key command (`]`, `[`, `g`).
    pending: Option<char>,
    scroll: usize,
    height: usize,
}

impl ReviewState {
    pub fn new(r: Review, owner: Option<String>) -> Result<Self, String> {
        let files: Vec<FileDiff> = serde_json::from_value(r.files)
            .map_err(|e| format!("bad review from the server: {e}"))?;
        let notes: Vec<Note> = serde_json::from_value(r.notes).unwrap_or_default();
        Ok(ReviewState {
            worktree: r.worktree,
            owner,
            base: r.base,
            files,
            notes,
            file: 0,
            cursor: 0,
            visual: None,
            pending: None,
            scroll: 0,
            height: 20,
        })
    }

    /// Replace the diff after a reload, staying on the same file when it is still there.
    pub fn reload(&mut self, fresh: ReviewState) {
        let path = self.files.get(self.file).map(|f| f.path.clone());
        let cursor = self.cursor;
        *self = fresh;
        if let Some(i) = path.and_then(|p| self.files.iter().position(|f| f.path == p)) {
            self.file = i;
            self.cursor = cursor.min(self.lines().len().saturating_sub(1));
        }
    }

    /// The current file's lines, each with the index of its hunk.
    pub fn lines(&self) -> Vec<(usize, &Line)> {
        let Some(f) = self.files.get(self.file) else {
            return Vec::new();
        };
        f.hunks
            .iter()
            .enumerate()
            .flat_map(|(h, hunk)| hunk.lines.iter().map(move |l| (h, l)))
            .collect()
    }

    /// Flat index of the first line of each hunk.
    pub fn hunk_starts(&self) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut last = usize::MAX;
        for (i, (h, _)) in self.lines().into_iter().enumerate() {
            if h != last {
                starts.push(i);
                last = h;
            }
        }
        starts
    }

    fn select_file(&mut self, i: usize) {
        self.file = i.min(self.files.len().saturating_sub(1));
        self.cursor = 0;
        self.visual = None;
        self.scroll = 0;
    }

    fn move_to(&mut self, i: usize) {
        self.cursor = i.min(self.lines().len().saturating_sub(1));
    }

    fn jump_hunk(&mut self, forward: bool) {
        let starts = self.hunk_starts();
        let target = if forward {
            starts.iter().copied().find(|&s| s > self.cursor)
        } else {
            starts.iter().copied().rev().find(|&s| s < self.cursor)
        };
        if let Some(t) = target {
            self.cursor = t;
        }
    }

    fn jump_file(&mut self, forward: bool) {
        let n = self.files.len();
        if forward && self.file + 1 < n {
            self.select_file(self.file + 1);
        } else if !forward && self.file > 0 {
            self.select_file(self.file - 1);
        }
    }

    /// New-side range (start, end) a note would get: the cursor line, or the selection.
    pub fn note_range(&self) -> Option<(u32, u32)> {
        let lines = self.lines();
        if lines.is_empty() {
            return None;
        }
        let here = note_line(&lines, self.cursor);
        let there = note_line(
            &lines,
            self.visual.unwrap_or(self.cursor).min(lines.len() - 1),
        );
        Some((here.min(there), here.max(there)))
    }

    /// Handle a key (spec RV-4, R-4).
    pub fn key(&mut self, k: KeyEvent) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(first) = self.pending.take() {
            return self.chord(first, k.code);
        }
        let half = (self.height / 2).max(1);
        match k.code {
            KeyCode::Char('q') => return Action::Back,
            KeyCode::Esc if self.visual.is_some() => self.visual = None,
            KeyCode::Esc => return Action::Back,
            KeyCode::Char('j') | KeyCode::Down => self.move_to(self.cursor + 1),
            KeyCode::Char('k') | KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Char('d') if ctrl => self.move_to(self.cursor + half),
            KeyCode::Char('u') if ctrl => self.cursor = self.cursor.saturating_sub(half),
            KeyCode::PageDown => self.move_to(self.cursor + self.height),
            KeyCode::PageUp => self.cursor = self.cursor.saturating_sub(self.height),
            KeyCode::Char('G') => self.move_to(usize::MAX),
            KeyCode::Char(c @ (']' | '[' | 'g')) => self.pending = Some(c),
            KeyCode::Char('r') => return Action::Reload,
            KeyCode::Char('V') => self.visual = self.visual.map_or(Some(self.cursor), |_| None),
            KeyCode::Char('a') => return self.add_note(),
            KeyCode::Char('e') => return self.edit(),
            _ => {}
        }
        Action::None
    }

    fn chord(&mut self, first: char, second: KeyCode) -> Action {
        match (first, second) {
            (']', KeyCode::Char('c')) => self.jump_hunk(true),
            ('[', KeyCode::Char('c')) => self.jump_hunk(false),
            (']', KeyCode::Char('f')) => self.jump_file(true),
            ('[', KeyCode::Char('f')) => self.jump_file(false),
            ('g', KeyCode::Char('g')) => self.cursor = 0,
            _ => {}
        }
        Action::None
    }

    fn add_note(&mut self) -> Action {
        let (Some(file), Some((start, end))) = (self.files.get(self.file), self.note_range())
        else {
            return Action::Warn("no line to put a note on".into());
        };
        let file = file.path.clone();
        self.visual = None;
        Action::AddNote { file, start, end }
    }

    fn edit(&self) -> Action {
        let (Some(file), Some((line, _))) =
            (self.files.get(self.file), self.note_range_at_cursor())
        else {
            return Action::Warn("no file to open".into());
        };
        Action::Edit {
            file: file.path.clone(),
            line,
        }
    }

    fn note_range_at_cursor(&self) -> Option<(u32, u32)> {
        let lines = self.lines();
        (!lines.is_empty()).then(|| {
            let l = note_line(&lines, self.cursor.min(lines.len() - 1));
            (l, l)
        })
    }

    /// Show a note straight away, before any reload.
    pub fn push_note(&mut self, note: Note) {
        self.notes.push(note);
    }
}

/// The new-side line a note on `lines[idx]` gets (spec R-4): its own, else the next
/// new-side line of the hunk (where a removed line was), else the one before; 1 when none.
pub fn note_line(lines: &[(usize, &Line)], idx: usize) -> u32 {
    let Some((hunk, line)) = lines.get(idx) else {
        return 1;
    };
    if let Some(n) = line.new {
        return n;
    }
    let same = |j: &usize| lines[*j].0 == *hunk;
    let after = (idx + 1..lines.len())
        .take_while(same)
        .find_map(|j| lines[j].1.new);
    let before = (0..idx).rev().take_while(same).find_map(|j| lines[j].1.new);
    after.or(before).unwrap_or(1)
}

/// What one screen row of the diff shows.
enum Item {
    Header(usize),
    Line(usize),
    Note(usize),
}

fn items(st: &ReviewState) -> Vec<Item> {
    let lines = st.lines();
    let path = st.files.get(st.file).map(|f| f.path.as_str()).unwrap_or("");
    let mut out = Vec::new();
    let mut last_hunk = usize::MAX;
    for (i, (h, l)) in lines.iter().enumerate() {
        if *h != last_hunk {
            out.push(Item::Header(*h));
            last_hunk = *h;
        }
        out.push(Item::Line(i));
        if let Some(n) = l.new {
            for (ni, note) in st.notes.iter().enumerate() {
                if note.file == path && note.end == n {
                    out.push(Item::Note(ni));
                }
            }
        }
    }
    out
}

pub fn draw(f: &mut Frame, area: Rect, st: &mut ReviewState) {
    let [head, body, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let name = st.worktree.rsplit('/').next().unwrap_or(&st.worktree);
    let base = st.base.chars().take(10).collect::<String>();
    let title = format!(" review {name}  base {base}  {} files", st.files.len());
    f.render_widget(Paragraph::new(Text::styled(title, bold(IRIS))), head);
    let left = (body.width / 4).clamp(24, 44).min(body.width / 2);
    let [files, diff] =
        Layout::horizontal([Constraint::Length(left), Constraint::Min(1)]).areas(body);
    draw_files(f, files, st);
    draw_diff(f, diff, st);
    let keys = "j/k move  ]c [c hunk  ]f [f file  a note  V range  e edit  r reload  q back";
    f.render_widget(Paragraph::new(Text::styled(keys, muted())), foot);
}

fn draw_files(f: &mut Frame, area: Rect, st: &ReviewState) {
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(muted());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let h = inner.height as usize;
    let top = (st.file + 1).saturating_sub(h);
    let mut rows = Vec::new();
    for (i, file) in st.files.iter().enumerate().skip(top).take(h) {
        let color = match file.status.as_str() {
            "A" => FOAM,
            "D" => LOVE,
            "R" => IRIS,
            _ => GOLD,
        };
        let stats = format!(" +{} -{}", file.added, file.removed);
        let room = (inner.width as usize).saturating_sub(stats.chars().count() + 3);
        let mut path: String = file
            .path
            .chars()
            .rev()
            .take(room)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if path.chars().count() < file.path.chars().count() && !path.is_empty() {
            path.replace_range(..path.chars().next().map_or(0, char::len_utf8), "…");
        }
        let bg = if i == st.file {
            Style::default().bg(SELECT_BG)
        } else {
            Style::default()
        };
        rows.push(
            Text::from(vec![
                Span::styled(format!("{} ", file.status), fg(color)),
                Span::styled(path, fg(TEXT)),
                Span::styled(format!(" +{}", file.added), fg(FOAM)),
                Span::styled(format!(" -{}", file.removed), fg(LOVE)),
            ])
            .style(bg),
        );
    }
    f.render_widget(Paragraph::new(rows), inner);
}

fn draw_diff(f: &mut Frame, area: Rect, st: &mut ReviewState) {
    st.height = area.height as usize;
    let all = items(st);
    let cursor_row = all
        .iter()
        .position(|it| matches!(it, Item::Line(i) if *i == st.cursor))
        .unwrap_or(0);
    let h = area.height as usize;
    let margin = 3.min(h / 2);
    if cursor_row < st.scroll + margin {
        st.scroll = cursor_row.saturating_sub(margin);
    } else if cursor_row + margin >= st.scroll + h {
        st.scroll = (cursor_row + margin + 1).saturating_sub(h);
    }
    let lines = st.lines();
    let (lo, hi) = match st.visual {
        Some(a) => (a.min(st.cursor), a.max(st.cursor)),
        None => (st.cursor, st.cursor),
    };
    let rows: Vec<Text> = all
        .iter()
        .skip(st.scroll)
        .take(h)
        .map(|it| match it {
            Item::Header(hi) => header_line(st, *hi),
            Item::Line(i) => diff_line(lines[*i].1, *i >= lo && *i <= hi, *i == st.cursor),
            Item::Note(n) => note_row(&st.notes[*n]),
        })
        .collect();
    if st.files.is_empty() {
        f.render_widget(
            Paragraph::new(Text::styled("  nothing changed", muted())),
            area,
        );
    } else {
        f.render_widget(Paragraph::new(rows), area);
    }
}

fn header_line(st: &ReviewState, hunk: usize) -> Text<'static> {
    let h = st.files.get(st.file).and_then(|f| f.hunks.get(hunk));
    let text = h.map_or(String::new(), |h| {
        format!("@@ -{} +{} @@", h.old_start, h.new_start)
    });
    Text::styled(text, fg(PINE))
}

fn diff_line(l: &Line, selected: bool, cursor: bool) -> Text<'static> {
    let (sign, color, bg) = match l.kind.as_str() {
        "+" => ("+", FOAM, Some(ADD_BG)),
        "-" => ("-", LOVE, Some(DEL_BG)),
        _ => (" ", TEXT, None),
    };
    let num = |n: Option<u32>| n.map_or("    ".to_string(), |n| format!("{n:>4}"));
    let text = l.text.replace('\t', "    ");
    let mut style = bg.map_or(Style::default(), |c| Style::default().bg(c));
    if selected {
        style = Style::default().bg(SELECT_BG);
    }
    if cursor {
        style = style.add_modifier(Modifier::BOLD | Modifier::REVERSED);
    }
    Text::from(vec![
        Span::styled(format!("{} {} ", num(l.old), num(l.new)), muted()),
        Span::styled(format!("{sign} "), fg(color)),
        Span::styled(text, fg(color)),
    ])
    .style(style)
}

fn note_row(n: &Note) -> Text<'static> {
    let range = if n.start == n.end {
        String::new()
    } else {
        format!(" (lines {}-{})", n.start, n.end)
    };
    Text::styled(format!("           ✎ {}{range}", n.text), fg(GOLD))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::Hunk;
    use crossterm::event::KeyEventKind;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn l(kind: &str, old: Option<u32>, new: Option<u32>, text: &str) -> Line {
        Line {
            kind: kind.into(),
            old,
            new,
            text: text.into(),
        }
    }

    fn sample() -> ReviewState {
        let h1 = Hunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                l(" ", Some(1), Some(1), "keep"),
                l("-", Some(2), None, "gone"),
                l("+", None, Some(2), "new two"),
                l(" ", Some(3), Some(3), "tail"),
            ],
        };
        let h2 = Hunk {
            old_start: 20,
            new_start: 20,
            lines: vec![
                l(" ", Some(20), Some(20), "x"),
                l("-", Some(21), None, "last gone"),
            ],
        };
        let f = |p: &str, hunks: Vec<Hunk>| FileDiff {
            path: p.into(),
            old_path: None,
            status: "M".into(),
            added: 1,
            removed: 1,
            hunks,
        };
        ReviewState {
            worktree: "/w/app.x".into(),
            owner: Some("s1".into()),
            base: "abcdef1234567".into(),
            files: vec![f("a.rs", vec![h1, h2]), f("b.rs", vec![])],
            notes: vec![],
            file: 0,
            cursor: 0,
            visual: None,
            pending: None,
            scroll: 0,
            height: 10,
        }
    }

    fn key(st: &mut ReviewState, c: char) -> Action {
        st.key(KeyEvent::new_with_kind(
            KeyCode::Char(c),
            KeyModifiers::NONE,
            KeyEventKind::Press,
        ))
    }

    #[test]
    fn removed_lines_attach_to_the_nearest_new_line() {
        let st = sample();
        let lines = st.lines();
        assert_eq!(note_line(&lines, 0), 1);
        assert_eq!(
            note_line(&lines, 1),
            2,
            "removed line: the line that took its place"
        );
        assert_eq!(note_line(&lines, 2), 2);
        assert_eq!(
            note_line(&lines, 5),
            20,
            "removed at hunk end: the line before"
        );
    }

    #[test]
    fn hunks_and_files_navigate_with_chords() {
        let mut st = sample();
        assert_eq!(st.hunk_starts(), vec![0, 4]);
        key(&mut st, ']');
        key(&mut st, 'c');
        assert_eq!(st.cursor, 4);
        key(&mut st, 'j');
        key(&mut st, '[');
        key(&mut st, 'c');
        assert_eq!(
            st.cursor, 4,
            "[c from inside a hunk goes to the previous start, which is itself above"
        );
        key(&mut st, '[');
        key(&mut st, 'c');
        assert_eq!(st.cursor, 0);
        key(&mut st, ']');
        key(&mut st, 'f');
        assert_eq!((st.file, st.cursor), (1, 0));
        key(&mut st, '[');
        key(&mut st, 'f');
        assert_eq!(st.file, 0);
    }

    #[test]
    fn cursor_is_clamped() {
        let mut st = sample();
        for _ in 0..20 {
            key(&mut st, 'j');
        }
        assert_eq!(st.cursor, 5);
        key(&mut st, 'g');
        key(&mut st, 'g');
        assert_eq!(st.cursor, 0);
        key(&mut st, 'G');
        assert_eq!(st.cursor, 5);
    }

    #[test]
    fn a_note_covers_the_selection_on_the_new_side() {
        let mut st = sample();
        key(&mut st, 'j');
        key(&mut st, 'V');
        key(&mut st, 'j');
        key(&mut st, 'j');
        assert_eq!(
            key(&mut st, 'a'),
            Action::AddNote {
                file: "a.rs".into(),
                start: 2,
                end: 3
            }
        );
        assert_eq!(st.visual, None);
        assert_eq!(
            key(&mut st, 'e'),
            Action::Edit {
                file: "a.rs".into(),
                line: 3
            }
        );
    }

    #[test]
    fn q_and_esc_leave_the_review_but_esc_ends_a_selection_first() {
        let mut st = sample();
        key(&mut st, 'V');
        assert_eq!(st.key(KeyEvent::from(KeyCode::Esc)), Action::None);
        assert_eq!(st.key(KeyEvent::from(KeyCode::Esc)), Action::Back);
        assert_eq!(key(&mut st, 'q'), Action::Back);
        assert_eq!(key(&mut st, 'r'), Action::Reload);
    }

    #[test]
    fn renders_files_diff_and_notes() {
        let mut st = sample();
        st.notes.push(Note {
            worktree: st.worktree.clone(),
            file: "a.rs".into(),
            start: 2,
            end: 2,
            text: "check this".into(),
        });
        let mut term = Terminal::new(TestBackend::new(80, 14)).expect("terminal");
        term.draw(|f| draw(f, f.area(), &mut st)).expect("draw");
        let out = format!("{}", term.backend());
        assert!(out.contains("review app.x"), "{out}");
        assert!(out.contains("a.rs"), "{out}");
        assert!(out.contains("new two"), "{out}");
        assert!(out.contains("✎ check this"), "{out}");
        assert!(out.contains("@@ -20 +20 @@"), "{out}");
    }
}
