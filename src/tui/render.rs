//! Drawing the main list and the dialogs (spec T-1 … T-4, SB-5).
use super::app::App;
use super::modal::{CleanupDialog, Modal};
use super::review;
use super::rows::{Kind, Row, fmt_dur, hint};
use super::theme::*;
use crate::model::{Session, State, Worktree};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    if let Some(st) = app.review.as_mut() {
        review::draw(f, area, st);
    } else {
        draw_list(f, area, app);
    }
    if app.review.is_some() {
        draw_status(
            f,
            Rect {
                y: area.bottom().saturating_sub(1),
                height: 1,
                ..area
            },
            app,
        );
    }
    if let Some(m) = &app.modal {
        draw_modal(f, area, m, app);
    }
}

fn draw_list(f: &mut Frame, area: Rect, app: &mut App) {
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let top_text = app
        .rows
        .get(app.cursor)
        .map_or("? help".to_string(), |r| hint(&r.kind));
    f.render_widget(Paragraph::new(Span::styled(top_text, muted())), top);
    let lines: Vec<ListItem> = app
        .rows
        .iter()
        .map(|r| ListItem::new(row_line(r, app.now, app.tick, &app.snap.default_harness)))
        .collect();
    let list = List::new(lines).highlight_style(Style::default().bg(SELECT_BG));
    app.list
        .select((!app.rows.is_empty()).then_some(app.cursor));
    f.render_stateful_widget(list, body, &mut app.list);
    draw_status(f, bottom, app);
}

/// The bottom line: the filter being typed, an error or note, else the server's messages.
fn draw_status(f: &mut Frame, area: Rect, app: &App) {
    let line = if app.filtering {
        Line::from(vec![
            Span::styled("/", bold(GOLD)),
            Span::raw(app.filter.clone()),
            Span::styled("▏", fg(GOLD)),
        ])
    } else if let Some(s) = &app.status {
        Line::styled(s.text.clone(), if s.error { fg(LOVE) } else { fg(FOAM) })
    } else if !app.filter.is_empty() {
        Line::styled(format!("filter: {}  (esc clears)", app.filter), muted())
    } else {
        Line::styled(app.snap.messages.join(" · "), muted())
    };
    f.render_widget(Paragraph::new(line), area);
}

/// State glyph of a session (spec T-2); the spinner follows `tick`.
pub fn state_span(state: State, tick: usize) -> Span<'static> {
    match state {
        State::Input => Span::styled("●", fg(GOLD)),
        State::Done => Span::styled("◆", fg(IRIS)),
        State::Working => Span::styled(SPINNER[tick % SPINNER.len()], fg(FOAM)),
        State::Untracked => Span::styled("◇", muted()),
    }
}

fn marker(folded: bool) -> &'static str {
    if folded { "▸" } else { "▾" }
}

/// One row as a styled line (spec T-2, T-3).
pub fn row_line(row: &Row, now: i64, tick: usize, default_harness: &str) -> Line<'static> {
    let mut spans = vec![Span::raw("  ".repeat(usize::from(row.depth)))];
    match &row.kind {
        Kind::Section {
            name,
            folded,
            count,
        } => {
            spans.push(Span::styled(
                format!("{} {name}", marker(*folded)),
                bold(IRIS),
            ));
            spans.push(Span::styled(format!("  {count}"), muted()));
        }
        Kind::Repo {
            name,
            folded,
            count,
        } => {
            spans.push(Span::styled(
                format!("{} {name}", marker(*folded)),
                bold(ROSE),
            ));
            spans.push(Span::styled(format!("  {count}"), muted()));
        }
        Kind::Session(s) => {
            session_spans(&mut spans, s, now, tick, default_harness);
            // Collapsed (T-9): how many worktrees → would show.
            if !s.expanded && !s.worktrees.is_empty() {
                let n = s.worktrees.len();
                let word = if n == 1 { "worktree" } else { "worktrees" };
                spans.push(Span::styled(format!("  ▸ {n} {word}"), muted()));
            }
        }
        Kind::Untracked(s) => session_spans(&mut spans, s, now, tick, default_harness),
        Kind::Worktree { wt, owner } => {
            worktree_spans(&mut spans, wt, owner.is_none(), now, default_harness)
        }
        Kind::AllHeader { folded } => spans.push(Span::styled(
            format!("{} All sessions", marker(*folded)),
            bold(MUTED),
        )),
        Kind::AllRepo { name, live, folded } => {
            let style = if *live { bold(TEXT) } else { fg(TEXT) };
            spans.push(Span::styled(format!("{} {name}", marker(*folded)), style));
        }
        Kind::AllWorktree { wt, folded } => {
            spans.push(Span::styled(
                format!("{} {}", marker(*folded), wt.name),
                fg(TEXT),
            ));
            if wt.live {
                spans.push(Span::styled("  live", muted()));
            }
        }
        Kind::Conversation { conv, .. } => {
            spans.push(
                conv.live
                    .map_or(Span::styled("·", muted()), |s| state_span(s, tick)),
            );
            spans.push(Span::styled(format!(" {}", conv.title), fg(TEXT)));
            if conv.harness != default_harness {
                spans.push(Span::styled(format!("  {}", conv.harness), muted()));
            }
            spans.push(Span::styled(
                format!("  {} ago", fmt_dur(now - conv.modified)),
                muted(),
            ));
        }
        Kind::Older(n) => spans.push(Span::styled(format!("… {n} older"), muted())),
    }
    Line::from(spans)
}

fn session_spans(
    out: &mut Vec<Span<'static>>,
    s: &Session,
    now: i64,
    tick: usize,
    default_harness: &str,
) {
    out.push(state_span(s.state, tick));
    let title = if !s.title.is_empty() {
        s.title.clone()
    } else {
        s.cwd
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("untracked")
            .to_string()
    };
    out.push(Span::styled(format!(" {title}"), fg(TEXT)));
    if s.state == State::Input && !s.detail.is_empty() {
        out.push(Span::styled(format!("  {}", s.detail), fg(GOLD)));
    }
    if s.harness != default_harness {
        out.push(Span::styled(format!("  {}", s.harness), muted()));
    }
    if s.state != State::Untracked {
        out.push(Span::styled(
            format!("  {}", fmt_dur(now - s.since)),
            muted(),
        ));
    }
}

fn worktree_spans(
    out: &mut Vec<Span<'static>>,
    wt: &Worktree,
    idle: bool,
    now: i64,
    default_harness: &str,
) {
    match &wt.pr {
        Some(pr) => out.push(Span::styled(PR_ICON, fg(pr_color(&pr.kind)))),
        None => out.push(Span::raw(" ")),
    }
    out.push(Span::styled(
        format!(" {}", wt.name),
        if idle { fg(TEXT) } else { fg(MUTED) },
    ));
    if let Some(pr) = &wt.pr {
        let (mark, color) = ci_mark(&pr.ci);
        out.push(Span::styled(
            format!("  #{}", pr.number),
            fg(pr_color(&pr.kind)),
        ));
        out.push(Span::styled(format!(" {mark}"), fg(color)));
    }
    if wt.notes > 0 {
        let word = if wt.notes == 1 { "note" } else { "notes" };
        out.push(Span::styled(format!("  {} {word}", wt.notes), fg(GOLD)));
    }
    if !idle {
        if wt.changes {
            out.push(Span::styled("  changes", fg(GOLD)));
        }
        return;
    }
    if wt.changes {
        out.push(Span::styled("  changes", fg(GOLD)));
    } else if let Some(t) = wt.last_chat {
        out.push(Span::styled(
            format!("  chat {} ago", fmt_dur(now - t)),
            muted(),
        ));
        if let Some(h) = wt.last_harness.as_deref().filter(|h| *h != default_harness) {
            out.push(Span::styled(format!(" {h}"), muted()));
        }
    } else {
        out.push(Span::styled("  no chat", muted()));
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn draw_modal(f: &mut Frame, area: Rect, modal: &Modal, app: &App) {
    let (title, lines): (String, Vec<Line>) = match modal {
        Modal::Input { title, value, .. } => (
            title.clone(),
            vec![
                Line::from(vec![Span::raw(value.clone()), Span::styled("▏", fg(GOLD))]),
                Line::raw(""),
                Line::styled("⏎ ok   esc cancel", muted()),
            ],
        ),
        Modal::Confirm { text, .. } => (
            text.clone(),
            vec![Line::raw(""), Line::styled("y yes   n no", muted())],
        ),
        Modal::Pick {
            title, items, sel, ..
        } => {
            let mut v: Vec<Line> = items
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let on = i == *sel;
                    Line::styled(
                        format!("{} {s}", if on { "▸" } else { " " }),
                        if on { bold(GOLD) } else { fg(TEXT) },
                    )
                })
                .collect();
            v.push(Line::raw(""));
            v.push(Line::styled("j/k choose   ⏎ ok   esc cancel", muted()));
            (title.clone(), v)
        }
        Modal::Cleanup(d) => ("Clean up".to_string(), cleanup_lines(d)),
        Modal::Help => ("Keys".to_string(), help_lines()),
    };
    let width = match modal {
        Modal::Help | Modal::Cleanup(_) => 90,
        _ => 64,
    };
    let rect = centered(
        area,
        width,
        lines.len() as u16 + 2 + u16::from(matches!(modal, Modal::Confirm { .. })),
    );
    let _ = app;
    f.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(fg(IRIS))
        .title(Span::styled(format!(" {title} "), bold(GOLD)));
    f.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        rect,
    );
}

fn cleanup_lines(d: &CleanupDialog) -> Vec<Line<'static>> {
    let mut v: Vec<Line> = d
        .plan
        .items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let name = it
                .worktree
                .rsplit('/')
                .next()
                .unwrap_or(&it.worktree)
                .to_string();
            let mark = if !it.removable {
                "[-]"
            } else if d.selected[i] {
                "[x]"
            } else {
                "[ ]"
            };
            let style = if it.removable { fg(TEXT) } else { muted() };
            let cursor = if i == d.sel { "▸" } else { " " };
            Line::from(vec![
                Span::styled(
                    format!("{cursor} {mark} {name}"),
                    if i == d.sel { bold(GOLD) } else { style },
                ),
                Span::styled(format!("  {}", it.reason), muted()),
            ])
        })
        .collect();
    if d.session.is_some() && d.plan.can_close_session {
        let mark = if d.close { "[x]" } else { "[ ]" };
        v.push(Line::styled(
            format!("  {mark} close the session too (c)"),
            fg(FOAM),
        ));
    }
    v.push(Line::raw(""));
    v.push(Line::styled(
        "j/k move   space toggle   ⏎ clean up   esc cancel",
        muted(),
    ));
    v
}

const KEYS: &[(&str, &str)] = &[
    ("↑↓ j k", "move"),
    ("← → h l", "fold / unfold (← also goes up one level)"),
    (
        "⏎",
        "jump in a session, expand a group, review a worktree, resume a conversation",
    ),
    ("v", "side by side review in nvim (diffview)"),
    ("n / N", "new worktree (N asks which harness)"),
    (
        "c / C",
        "continue or start in an idle worktree (C: new conversation, asks the harness)",
    ),
    ("o", "open the PR"),
    ("y", "copy the worktree's notes"),
    ("s", "send notes to the session (asks if it isn't done)"),
    ("m", "move a session to a section"),
    ("S", "new section"),
    ("R", "rename a section"),
    ("d", "delete a section"),
    (
        "X",
        "clean up a session's or an idle worktree's landed work",
    ),
    ("r", "refresh"),
    ("/", "filter (esc clears)"),
    ("?", "this help"),
    ("q", "quit"),
];

fn help_lines() -> Vec<Line<'static>> {
    let mut v: Vec<Line> = KEYS
        .iter()
        .map(|(k, d)| {
            Line::from(vec![
                Span::styled(format!("{k:<9}"), bold(GOLD)),
                Span::styled((*d).to_string(), fg(TEXT)),
            ])
        })
        .collect();
    v.push(Line::raw(""));
    v.push(Line::from(vec![
        Span::styled("● ", fg(GOLD)),
        Span::raw("needs input   "),
        Span::styled("◆ ", fg(IRIS)),
        Span::raw("done   "),
        Span::styled("⠋ ", fg(FOAM)),
        Span::raw("working   "),
        Span::styled("◇ ", muted()),
        Span::raw("untracked pane"),
    ]));
    v.push(Line::from(vec![
        Span::raw("CI: "),
        Span::styled("✓ ", fg(FOAM)),
        Span::raw("passing  "),
        Span::styled("✗ ", fg(LOVE)),
        Span::raw("failing  "),
        Span::styled("… ", fg(GOLD)),
        Span::raw("pending  "),
        Span::styled("• ", muted()),
        Span::raw("none"),
    ]));
    v.push(Line::from(vec![
        Span::raw("PR: "),
        Span::styled(format!("{PR_ICON} "), fg(pr_color("merged"))),
        Span::raw("merged  "),
        Span::styled(format!("{PR_ICON} "), fg(pr_color("closed"))),
        Span::raw("closed  "),
        Span::styled(format!("{PR_ICON} "), fg(pr_color("draft"))),
        Span::raw("draft  "),
        Span::styled(format!("{PR_ICON} "), fg(pr_color("approved"))),
        Span::raw("approved  "),
        Span::styled(format!("{PR_ICON} "), fg(pr_color("changes_requested"))),
        Span::raw("changes requested  "),
        Span::styled(format!("{PR_ICON} "), fg(pr_color("in_review"))),
        Span::raw("in review"),
    ]));
    v.push(Line::styled(
        "Review: j/k scroll  ]c [c hunk  ]f [f file  a note  V range  e edit  r reload  q back",
        muted(),
    ));
    v
}

#[cfg(test)]
mod tests {
    use super::super::rows::fixtures::*;
    use super::*;
    use crate::client::testing::fake;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use serde_json::json;

    fn app_with(snap: crate::model::Snapshot) -> App {
        let (conn, _ev) = fake(|_| Ok(json!(null)));
        let mut app = App::new(conn, None);
        app.snap = snap;
        app.rebuild_rows();
        app.now = 160;
        app
    }

    fn screen(app: &mut App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        term.draw(|f| draw(f, app)).expect("draw");
        format!("{}", term.backend())
    }

    #[test]
    fn main_list_shows_sections_repos_rows_and_hint() {
        let mut snap = snapshot();
        snap.repos[0].sessions[1].harness = "pi".into();
        snap.repos[0].idle[0].changes = false;
        snap.repos[0].idle[0].last_chat = Some(100 - 7200);
        let mut app = app_with(snap);
        app.cursor = 3;
        let out = screen(&mut app, 80, 16);
        for want in [
            "Focus",
            "app",
            "● Fix login",
            "◆ Docs",
            "app.login",
            "Refactor",
            "pi",
            "◇",
            "app.old",
            "chat 2h ago",
            "▸ All sessions",
            "⏎ jump",
        ] {
            assert!(out.contains(want), "missing {want:?} in\n{out}");
        }
        assert!(out.contains("1m"), "time in state: {out}");
    }

    #[test]
    fn pr_ci_and_notes_show_on_worktree_rows() {
        let mut snap = snapshot();
        snap.repos[0].sessions[0].worktrees[0].notes = 2;
        snap.repos[0].sessions[0].worktrees[0].pr = Some(crate::model::Pr {
            number: 42,
            url: "u".into(),
            kind: "approved".into(),
            ci: "failing".into(),
        });
        let mut app = app_with(snap);
        let out = screen(&mut app, 80, 16);
        assert!(out.contains("#42 ✗"), "{out}");
        assert!(out.contains("2 notes"), "{out}");
    }

    #[test]
    fn help_overlay_lists_keys_and_legend() {
        let mut app = app_with(snapshot());
        app.modal = Some(Modal::Help);
        let out = screen(&mut app, 100, 40);
        assert!(out.contains("clean up a session"), "{out}");
        assert!(out.contains("needs input"), "{out}");
    }

    #[test]
    fn errors_show_in_the_status_line() {
        let mut app = app_with(snapshot());
        app.warn("session is working");
        let out = screen(&mut app, 80, 10);
        assert!(out.contains("session is working"), "{out}");
    }
}
