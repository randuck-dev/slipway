//! The session view next to the sidebar (spec VW-1 … VW-9, J-1).
//!
//! The slipway window has two panes: the sidebar (this TUI) and the view slot.
//! Showing a session swaps its real pane into the slot with `swap-pane`; the slot's
//! placeholder takes its place at home and remembers which pane it stands for
//! (pane option `@slipway_placeholder_for`), so a crashed slipway can be repaired on the
//! next start (VW-7). All marks carry `@slipway_owner` (the sidebar pane), so a second
//! slipway never repairs the first one's panes.
use crate::harness;
use crate::proc::Runner;
use crate::tmux::{Tmux, ViewPane, is_pane_id};
use std::collections::HashSet;

/// Sidebar columns when `SLIPWAY_SIDEBAR_WIDTH` is unset or bad (VW-1).
pub const DEFAULT_WIDTH: u16 = 48;
/// The view keeps at least this many columns when the window is narrow.
const MIN_VIEW: u16 = 10;
const IDLE_TEXT: &str = "⏎ on a session shows it here";
const LENT_TEXT: &str = "shown in slipway";

const OPT_SLOT: &str = "@slipway_slot";
const OPT_FOR: &str = "@slipway_placeholder_for";
const OPT_OWNER: &str = "@slipway_owner";

/// Sleeps with a dim message in the middle, redrawn on resize.
const PLACEHOLDER_SCRIPT: &str = r#"txt=$1
draw() {
  r=$(tput lines 2>/dev/null || echo 24); c=$(tput cols 2>/dev/null || echo 80)
  col=$(( (c - ${#txt}) / 2 )); [ "$col" -lt 1 ] && col=1
  printf '\033[?25l\033[2J\033[%d;%dH\033[2m%s\033[0m' $((r / 2 + 1)) "$col" "$txt"
}
trap draw WINCH; draw
while :; do sleep 3600 & wait $!; done"#;

/// The command a placeholder pane runs (VW-1, VW-2).
pub fn placeholder_argv(text: &str) -> Vec<String> {
    ["sh", "-c", PLACEHOLDER_SCRIPT, "sh", text]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Sidebar width from `SLIPWAY_SIDEBAR_WIDTH`: a number from 10 up, else 48 (VW-1).
pub fn sidebar_width(env: Option<&str>) -> u16 {
    env.and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|w| *w >= 10)
        .unwrap_or(DEFAULT_WIDTH)
}

/// What the slot shows right now.
#[derive(Debug, Clone, PartialEq)]
enum Shown {
    /// A real pane swapped in, and the placeholder that took its place (VW-2).
    Pane { lent: String, placeholder: String },
    /// A background session's attach command running in the slot (VW-5); its session id.
    Attached(String),
}

pub struct View {
    tmux: Tmux,
    /// The sidebar pane: this TUI.
    own: String,
    /// The tmux client the TUI runs in, switched back to slipway after a show.
    client: Option<String>,
    width: u16,
    /// The pane in the slot's place (a placeholder, or the lent pane).
    slot: Option<String>,
    shown: Option<Shown>,
}

fn find<'a>(panes: &'a [ViewPane], id: &str) -> Option<&'a ViewPane> {
    panes.iter().find(|p| p.id == id)
}

/// Swaps back panes lent by a dead slipway and removes its slots (VW-7). Marks of
/// a live slipway (owner pane still exists, and isn't ours) are left alone.
fn repair(tmux: &Tmux, own: &str) -> Result<(), String> {
    let panes = tmux.view_panes().map_err(|e| e.to_string())?;
    let ids: HashSet<&str> = panes.iter().map(|p| p.id.as_str()).collect();
    let stale = |p: &ViewPane| p.owner == own || !ids.contains(p.owner.as_str());
    for q in panes
        .iter()
        .filter(|p| !p.placeholder_for.is_empty() && stale(p))
    {
        if let Some(lent) = find(&panes, &q.placeholder_for)
            && lent.window_id != q.window_id
        {
            let _ = tmux.swap_panes(&lent.id, &q.id);
        }
        let _ = tmux.close_pane(&q.id);
    }
    for s in panes.iter().filter(|p| !p.slot.is_empty() && stale(p)) {
        let _ = tmux.close_pane(&s.id);
    }
    Ok(())
}

impl View {
    /// The view for the TUI in this tmux pane, if it runs locally inside tmux (VW-1, VW-9).
    pub fn local(client: Option<String>) -> Result<Option<View>, String> {
        let pane = std::env::var("TMUX_PANE").unwrap_or_default();
        if std::env::var_os("TMUX").is_none() || !is_pane_id(&pane) {
            return Ok(None);
        }
        let width = sidebar_width(std::env::var("SLIPWAY_SIDEBAR_WIDTH").ok().as_deref());
        View::start(Tmux::new(Runner::new()), &pane, client, width).map(Some)
    }

    /// Repairs leftovers, then splits the slipway window (VW-1, VW-7).
    pub fn start(
        tmux: Tmux,
        own: &str,
        client: Option<String>,
        width: u16,
    ) -> Result<View, String> {
        repair(&tmux, own)?;
        let mut v = View {
            tmux,
            own: own.to_string(),
            client,
            width,
            slot: None,
            shown: None,
        };
        v.make_slot()?;
        Ok(v)
    }

    #[cfg(test)]
    fn shown_pane(&self) -> Option<&str> {
        match &self.shown {
            Some(Shown::Pane { lent, .. }) => Some(lent),
            _ => None,
        }
    }

    fn err(e: impl std::fmt::Display) -> String {
        e.to_string()
    }

    /// A fresh placeholder next to the sidebar, marked as the slot (VW-1).
    fn make_slot(&mut self) -> Result<(), String> {
        let id = self
            .tmux
            .split_beside(&self.own, &placeholder_argv(IDLE_TEXT))
            .map_err(Self::err)?;
        self.mark_idle(&id);
        self.slot = Some(id);
        self.fit_width();
        Ok(())
    }

    /// Marks a pane as this slipway's idle slot placeholder.
    fn mark_idle(&self, pane: &str) {
        let t = &self.tmux;
        let _ = t.set_pane_option(pane, OPT_FOR, None);
        let _ = t.set_pane_option(pane, OPT_SLOT, Some(&self.own));
        let _ = t.set_pane_option(pane, OPT_OWNER, Some(&self.own));
    }

    /// Resets a placeholder to its idle text and marks.
    fn idle(&self, pane: &str) {
        self.mark_idle(pane);
        let _ = self.tmux.respawn(pane, &placeholder_argv(IDLE_TEXT));
    }

    fn ensure_slot(&mut self) -> Result<String, String> {
        let panes = self.tmux.view_panes().map_err(Self::err)?;
        let alive = self.slot.as_deref().and_then(|s| find(&panes, s)).is_some();
        if !alive {
            self.slot = None;
            self.make_slot()?;
        }
        self.slot.clone().ok_or_else(|| "no view slot".to_string())
    }

    /// Keeps the sidebar at its width, within the window (VW-1).
    fn fit_width(&self) {
        let Ok(panes) = self.tmux.view_panes() else {
            return;
        };
        let Some(me) = find(&panes, &self.own) else {
            return;
        };
        if me.width >= me.window_width {
            return; // no slot beside it
        }
        let want = self.width.min(me.window_width.saturating_sub(MIN_VIEW + 1));
        if want > 0 && me.width != want {
            let _ = self.tmux.resize_width(&self.own, want);
        }
    }

    /// Gives the sidebar the whole window while a review is open, so the diff
    /// isn't squeezed into the sidebar's width; the view comes back after.
    pub fn zoom_sidebar(&self, zoomed: bool) {
        let _ = self.tmux.set_zoom(&self.own, zoomed);
    }

    /// Gives the view's pane focus, and brings the client back to the slipway window.
    fn focus(&self, pane: &str) {
        match &self.client {
            Some(c) => {
                let _ = self.tmux.jump_to_pane(pane, Some(c));
            }
            None => {
                let _ = self.tmux.select_pane(pane);
            }
        }
    }

    /// Shows a session's real pane in the slot (VW-2, VW-3, VW-6).
    pub fn show_pane(&mut self, pane: &str) -> Result<(), String> {
        if let Some(Shown::Pane { lent, .. }) = &self.shown
            && lent == pane
        {
            self.focus(pane);
            return Ok(());
        }
        let panes = self.tmux.view_panes().map_err(Self::err)?;
        let target = find(&panes, pane).ok_or_else(|| format!("pane {pane} no longer exists"))?;
        let home = find(&panes, &self.own).map(|p| p.window_id.clone());
        if home.as_deref() == Some(target.window_id.as_str()) {
            return Err(format!("{pane} is in the slipway window already"));
        }
        self.restore();
        let slot = self.ensure_slot()?;
        self.tmux.swap_panes(pane, &slot).map_err(Self::err)?;
        // The placeholder now sits in the pane's old place and remembers it.
        let t = &self.tmux;
        let _ = t.set_pane_option(&slot, OPT_SLOT, None);
        let _ = t.set_pane_option(&slot, OPT_OWNER, Some(&self.own));
        let _ = t.set_pane_option(&slot, OPT_FOR, Some(pane));
        let _ = t.respawn(&slot, &placeholder_argv(LENT_TEXT));
        self.shown = Some(Shown::Pane {
            lent: pane.to_string(),
            placeholder: slot,
        });
        self.slot = Some(pane.to_string());
        self.fit_width();
        self.focus(pane);
        Ok(())
    }

    /// Runs a background session's attach command in the slot (VW-5).
    pub fn show_background(&mut self, harness_name: &str, session_id: &str) -> Result<(), String> {
        if self.shown == Some(Shown::Attached(session_id.to_string())) {
            if let Some(s) = self.slot.clone() {
                self.focus(&s);
            }
            return Ok(());
        }
        let h = harness::by_name(harness_name)
            .ok_or_else(|| format!("unknown harness {harness_name}"))?;
        let bg = self
            .tmux
            .background_sessions()
            .map_err(Self::err)?
            .into_iter()
            .find(|b| b.session_id == session_id)
            .ok_or("background session not found")?;
        let argv = h
            .attach(&bg.id)
            .ok_or_else(|| format!("{harness_name} has no background sessions"))?;
        self.show_command(session_id, &argv)
    }

    /// The slot runs `argv` until something else is shown or slipway quits (VW-5).
    fn show_command(&mut self, key: &str, argv: &[String]) -> Result<(), String> {
        self.restore();
        let slot = self.ensure_slot()?;
        self.tmux.respawn(&slot, argv).map_err(Self::err)?;
        self.shown = Some(Shown::Attached(key.to_string()));
        self.focus(&slot);
        Ok(())
    }

    /// Puts the slot back to its placeholder: the lent pane goes home (VW-3, VW-7, VW-8).
    pub fn restore(&mut self) {
        match self.shown.take() {
            None => {}
            Some(Shown::Attached(_)) => {
                if let Some(s) = self.slot.clone() {
                    self.idle(&s);
                }
            }
            Some(Shown::Pane { lent, placeholder }) => self.restore_pane(&lent, &placeholder),
        }
    }

    fn restore_pane(&mut self, lent: &str, placeholder: &str) {
        let Ok(panes) = self.tmux.view_panes() else {
            return;
        };
        let t = &self.tmux;
        match (find(&panes, lent), find(&panes, placeholder)) {
            (Some(_), Some(_)) => {
                if t.swap_panes(lent, placeholder).is_ok() {
                    self.slot = Some(placeholder.to_string());
                    self.idle(placeholder);
                }
            }
            // Its home is gone: the pane gets a window of its own.
            (Some(_), None) => {
                let _ = t.break_out(lent);
                self.slot = None;
            }
            // VW-8: the session ended; the placeholder moves into the slot.
            (None, Some(_)) => {
                if t.join_beside(placeholder, &self.own).is_ok() {
                    self.slot = Some(placeholder.to_string());
                    self.idle(placeholder);
                    self.fit_width();
                }
            }
            (None, None) => self.slot = None,
        }
    }

    /// Housekeeping, about once a second: a lent pane that ended (VW-8), a
    /// slot that was closed, the sidebar width (VW-1). True when the slot changed.
    pub fn tick(&mut self) -> bool {
        let Ok(panes) = self.tmux.view_panes() else {
            return false;
        };
        let slot_alive = self.slot.as_deref().and_then(|s| find(&panes, s)).is_some();
        let mut changed = false;
        match self.shown.clone() {
            Some(Shown::Pane { lent, .. }) if find(&panes, &lent).is_none() => {
                self.restore();
                changed = true;
            }
            Some(Shown::Attached(_)) if !slot_alive => {
                self.shown = None;
                self.slot = None;
                changed = true;
            }
            _ => {}
        }
        if !changed && (self.slot.is_none() || !slot_alive) {
            self.slot = None;
            let _ = self.make_slot();
        }
        self.fit_width();
        changed
    }

    /// Swaps back what is lent and removes the slot (VW-7). Safe to call twice.
    pub fn close(&mut self) {
        self.restore();
        if let Some(s) = self.slot.take() {
            let _ = self.tmux.close_pane(&s);
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::Duration;

    /// A private tmux server on a short socket dir; killed on drop. Pane %0 (the
    /// "sidebar") runs cat in window main:0.
    struct Srv {
        dir: std::path::PathBuf,
        name: String,
        tmux: Tmux,
    }

    impl Srv {
        fn start() -> Option<Srv> {
            Command::new("tmux").arg("-V").output().ok()?;
            let id = format!("{:x}", fastrand::u32(..));
            let dir = std::path::PathBuf::from(format!("/tmp/slipway-v{id}"));
            std::fs::create_dir_all(&dir).ok()?;
            let name = format!("av{id}");
            let s = Srv {
                tmux: Tmux::new(Runner::new())
                    .with_socket(&name)
                    .with_env("TMUX_TMPDIR", dir.to_str()?),
                dir,
                name,
            };
            let ok = s
                .cmd(&[
                    "new-session",
                    "-d",
                    "-s",
                    "main",
                    "-x",
                    "100",
                    "-y",
                    "30",
                    "cat",
                ])
                .is_some();
            ok.then_some(s)
        }

        fn cmd(&self, args: &[&str]) -> Option<String> {
            let o = Command::new("tmux")
                .args(["-L", &self.name])
                .args(args)
                .env("TMUX_TMPDIR", &self.dir)
                .env_remove("TMUX")
                .output()
                .ok()?;
            o.status
                .success()
                .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        }

        /// A new window running a shell snippet; its pane id.
        fn window(&self, script: &str) -> String {
            self.cmd(&[
                "new-window",
                "-d",
                "-P",
                "-F",
                "#{pane_id}",
                "sh",
                "-c",
                script,
            ])
            .expect("new window")
        }

        fn panes(&self) -> Vec<ViewPane> {
            self.tmux.view_panes().expect("panes")
        }

        fn pane(&self, id: &str) -> Option<ViewPane> {
            self.panes().into_iter().find(|p| p.id == id)
        }

        fn window_of(&self, id: &str) -> String {
            self.pane(id).map(|p| p.window_id).unwrap_or_default()
        }

        fn in_window(&self, window: &str) -> usize {
            self.panes()
                .iter()
                .filter(|p| p.window_id == window)
                .count()
        }

        fn text(&self, pane: &str) -> String {
            self.cmd(&["capture-pane", "-p", "-t", pane])
                .unwrap_or_default()
        }

        fn wait_text(&self, pane: &str, needle: &str) -> bool {
            for _ in 0..60 {
                if self.text(pane).contains(needle) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        }

        fn view(&self) -> View {
            View::start(self.tmux.clone(), "%0", None, 30).expect("view")
        }
    }

    impl Drop for Srv {
        fn drop(&mut self) {
            let _ = self.cmd(&["kill-server"]);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    macro_rules! srv {
        () => {
            match Srv::start() {
                Some(s) => s,
                None => {
                    eprintln!("skipped: no tmux");
                    return;
                }
            }
        };
    }

    const SESSION: &str = "echo hello-from-session; sleep 600";

    #[test]
    fn width_comes_from_the_environment_with_a_floor() {
        assert_eq!(sidebar_width(None), 48);
        assert_eq!(sidebar_width(Some("60")), 60);
        assert_eq!(sidebar_width(Some(" 33 ")), 33);
        for bad in ["", "x", "3", "-5", "99999"] {
            assert_eq!(sidebar_width(Some(bad)), 48, "{bad:?}");
        }
    }

    #[test]
    fn start_splits_the_window_and_sets_the_sidebar_width() {
        let s = srv!();
        let v = s.view();
        let slipway = s.window_of("%0");
        assert_eq!(s.in_window(&slipway), 2);
        assert_eq!(s.pane("%0").map(|p| p.width), Some(30));
        let slot = v.slot.clone().expect("slot");
        let p = s.pane(&slot).expect("slot pane");
        assert_eq!((p.slot.as_str(), p.owner.as_str()), ("%0", "%0"));
        assert!(s.wait_text(&slot, "shows it here"), "{}", s.text(&slot));
    }

    #[test]
    fn show_swaps_the_real_pane_in_and_leaves_a_marked_placeholder() {
        let s = srv!();
        let mut v = s.view();
        let slipway = s.window_of("%0");
        let p = s.window(SESSION);
        let home = s.window_of(&p);
        assert!(s.wait_text(&p, "hello-from-session"));
        v.show_pane(&p).expect("show");
        assert_eq!(
            s.window_of(&p),
            slipway,
            "the real pane is in the slipway window"
        );
        assert!(
            s.wait_text(&p, "hello-from-session"),
            "same pane, same screen"
        );
        let q = s
            .panes()
            .into_iter()
            .find(|x| x.placeholder_for == p)
            .expect("placeholder");
        assert_eq!(q.window_id, home);
        assert!(s.wait_text(&q.id, "shown in slipway"), "{}", s.text(&q.id));
        assert_eq!(v.shown_pane(), Some(p.as_str()));
        assert_eq!(s.pane("%0").map(|x| x.width), Some(30));
    }

    #[test]
    fn showing_another_session_swaps_the_first_back() {
        let s = srv!();
        let mut v = s.view();
        let slipway = s.window_of("%0");
        let (a, b) = (s.window(SESSION), s.window(SESSION));
        let (home_a, home_b) = (s.window_of(&a), s.window_of(&b));
        v.show_pane(&a).expect("a");
        v.show_pane(&b).expect("b");
        assert_eq!(s.window_of(&a), home_a);
        assert_eq!(s.window_of(&b), slipway);
        assert_eq!(s.in_window(&home_a), 1, "no placeholder left behind");
        assert_eq!(s.in_window(&slipway), 2);
        let marks: Vec<_> = s
            .panes()
            .into_iter()
            .filter(|x| !x.placeholder_for.is_empty())
            .collect();
        assert_eq!(marks.len(), 1);
        assert_eq!(
            (
                marks[0].placeholder_for.as_str(),
                marks[0].window_id.as_str()
            ),
            (b.as_str(), home_b.as_str())
        );
        // ⏎ on the shown one again only focuses it (VW-3).
        v.show_pane(&b).expect("again");
        assert_eq!(s.window_of(&b), slipway);
    }

    #[test]
    fn a_lent_pane_that_ends_leaves_the_placeholder_in_the_slot() {
        let s = srv!();
        let mut v = s.view();
        let slipway = s.window_of("%0");
        let p = s.window(SESSION);
        let home = s.window_of(&p);
        v.show_pane(&p).expect("show");
        s.cmd(&["kill-pane", "-t", &p]).expect("kill");
        assert!(v.tick(), "tick notices");
        assert_eq!(s.in_window(&slipway), 2);
        assert!(
            s.in_window(&home) == 0,
            "its old window is gone with the placeholder"
        );
        let slot = v.slot.clone().expect("slot");
        assert_eq!(s.window_of(&slot), slipway);
        let q = s.pane(&slot).expect("pane");
        assert_eq!(q.placeholder_for, "");
        assert_eq!(q.slot, "%0");
        assert!(s.wait_text(&slot, "shows it here"));
        assert!(v.shown_pane().is_none());
    }

    #[test]
    fn the_next_start_repairs_what_a_dead_slipway_lent() {
        let s = srv!();
        let p = s.window(SESSION);
        let home = s.window_of(&p);
        let mut v = s.view();
        v.show_pane(&p).expect("show");
        // A crash: no Drop, nothing swapped back.
        std::mem::forget(v);
        assert_ne!(s.window_of(&p), home);
        let v = s.view();
        assert_eq!(s.window_of(&p), home, "swapped back");
        assert_eq!(s.in_window(&home), 1);
        let marked = s
            .panes()
            .into_iter()
            .filter(|x| !x.placeholder_for.is_empty())
            .count();
        assert_eq!(marked, 0);
        let slots = s.panes().into_iter().filter(|x| !x.slot.is_empty()).count();
        assert_eq!(slots, 1, "one fresh slot, the old one is gone");
        drop(v);
    }

    #[test]
    fn repair_works_when_the_old_sidebar_pane_is_gone_too() {
        let s = srv!();
        let p = s.window(SESSION);
        let home = s.window_of(&p);
        let old_side = s.window("cat");
        let mut v = View::start(s.tmux.clone(), &old_side, None, 30).expect("view");
        v.show_pane(&p).expect("show");
        std::mem::forget(v);
        s.cmd(&["kill-pane", "-t", &old_side])
            .expect("sidebar dies");
        let _v = s.view();
        assert_eq!(s.window_of(&p), home);
        assert_eq!(s.in_window(&home), 1);
        assert!(s.panes().iter().all(|x| x.placeholder_for.is_empty()));
    }

    #[test]
    fn another_live_slipway_is_left_alone() {
        let s = srv!();
        let p = s.window(SESSION);
        let other = s.window("cat");
        let mut v1 = View::start(s.tmux.clone(), &other, None, 30).expect("first");
        v1.show_pane(&p).expect("show");
        let slipway1 = s.window_of(&p);
        let _v2 = s.view();
        assert_eq!(s.window_of(&p), slipway1, "still lent to the live one");
        assert!(s.panes().iter().any(|x| x.placeholder_for == p));
    }

    #[test]
    fn closing_swaps_back_and_removes_the_slot() {
        let s = srv!();
        let mut v = s.view();
        let slipway = s.window_of("%0");
        let p = s.window(SESSION);
        let home = s.window_of(&p);
        v.show_pane(&p).expect("show");
        v.close();
        assert_eq!(s.window_of(&p), home);
        assert_eq!(s.in_window(&home), 1);
        assert_eq!(s.in_window(&slipway), 1);
        assert!(
            s.panes()
                .iter()
                .all(|x| x.slot.is_empty() && x.placeholder_for.is_empty())
        );
        v.close(); // twice is fine
    }

    #[test]
    fn dropping_the_view_cleans_up_like_close() {
        let s = srv!();
        let p = s.window(SESSION);
        let home = s.window_of(&p);
        {
            let mut v = s.view();
            v.show_pane(&p).expect("show");
        }
        assert_eq!(s.window_of(&p), home);
        assert_eq!(s.in_window(&s.window_of("%0")), 1);
    }

    #[test]
    fn the_sidebar_keeps_its_width_and_fits_a_narrow_window() {
        let s = srv!();
        let mut v = s.view();
        let slipway = s.window_of("%0");
        s.cmd(&["resize-pane", "-t", "%0", "-x", "60"])
            .expect("drag");
        v.tick();
        assert_eq!(s.pane("%0").map(|p| p.width), Some(30));
        s.cmd(&["resize-window", "-t", &slipway, "-x", "35"])
            .expect("narrow");
        v.tick();
        let w = s.pane("%0").map(|p| p.width).unwrap_or(0);
        assert!((1..=24).contains(&w), "{w}");
    }

    #[test]
    fn a_closed_slot_comes_back() {
        let s = srv!();
        let mut v = s.view();
        let slot = v.slot.clone().expect("slot");
        s.cmd(&["kill-pane", "-t", &slot]).expect("kill");
        v.tick();
        let now = v.slot.clone().expect("new slot");
        assert_ne!(now, slot);
        assert_eq!(s.in_window(&s.window_of("%0")), 2);
    }

    #[test]
    fn a_pane_that_is_gone_cannot_be_shown() {
        let s = srv!();
        let mut v = s.view();
        assert!(v.show_pane("%999").is_err());
        assert!(v.show_pane("main:0.1").is_err());
        assert!(v.show_pane("%0").is_err(), "the sidebar itself");
    }

    #[test]
    fn an_attached_command_runs_in_the_slot_and_ends_with_the_view() {
        let s = srv!();
        let mut v = s.view();
        let argv = ["sh", "-c", "echo attached-here; sleep 600"].map(String::from);
        v.show_command("sess", &argv).expect("attach");
        let slot = v.slot.clone().expect("slot");
        assert!(s.wait_text(&slot, "attached-here"));
        let p = s.window(SESSION);
        v.show_pane(&p).expect("switch away");
        assert_eq!(s.window_of(&p), s.window_of("%0"));
        v.close();
        assert_eq!(s.in_window(&s.window_of("%0")), 1);
    }
}
