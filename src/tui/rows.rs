//! Rows of the main list, built from a snapshot (spec T-1 … T-3, T-7).
use crate::model::{Conversation, HistoryWorktree, Session, Snapshot, Worktree};

/// What a row shows; the data it needs to act on is kept with it.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Section {
        name: String,
        folded: bool,
        count: usize,
    },
    Repo {
        name: String,
        folded: bool,
        count: usize,
    },
    Session(Session),
    Untracked(Session),
    /// A worktree under a session (`owner` = its id) or an idle one (None).
    Worktree {
        wt: Worktree,
        owner: Option<String>,
    },
    AllHeader {
        folded: bool,
    },
    AllRepo {
        name: String,
        live: bool,
        folded: bool,
    },
    AllWorktree {
        wt: HistoryWorktree,
        folded: bool,
    },
    Conversation {
        conv: Conversation,
        cwd: String,
    },
    Older(usize),
}

/// One line of the list. `key` is stable across refreshes (spec T-7); for
/// folding rows it is also the key of `Call::Fold`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: String,
    /// Key of the row this one hangs under: where the cursor goes when this one is gone.
    pub parent: Option<String>,
    pub depth: u16,
    pub kind: Kind,
    /// Repo argument for new worktrees: its root, else its name.
    pub repo: Option<String>,
}

impl Row {
    /// (fold key, folded) for rows that fold.
    pub fn fold(&self) -> Option<(&str, bool)> {
        match &self.kind {
            Kind::Section { folded, .. }
            | Kind::Repo { folded, .. }
            | Kind::AllHeader { folded }
            | Kind::AllRepo { folded, .. }
            | Kind::AllWorktree { folded, .. } => Some((&self.key, *folded)),
            // A session folds its worktrees (T-9), when it has any.
            Kind::Session(s) if !s.worktrees.is_empty() => Some((&self.key, !s.expanded)),
            _ => None,
        }
    }

    /// The worktree path a row stands for, if it is one.
    pub fn worktree_path(&self) -> Option<&str> {
        match &self.kind {
            Kind::Worktree { wt, .. } => Some(&wt.path),
            Kind::AllWorktree { wt, .. } => Some(&wt.path),
            _ => None,
        }
    }
}

struct Builder<'a> {
    snap: &'a Snapshot,
    filter: String,
    rows: Vec<Row>,
}

/// All rows in order (spec T-1). A filter (case-insensitive, over titles and
/// names) keeps matching rows and what they hang under, and ignores folds.
pub fn build(snap: &Snapshot, filter: &str) -> Vec<Row> {
    let mut b = Builder {
        snap,
        filter: filter.trim().to_lowercase(),
        rows: Vec::new(),
    };
    b.sections();
    b.repos();
    b.all();
    b.rows
}

/// The repo argument for a repo name: its root when the snapshot knows it.
fn repo_arg(snap: &Snapshot, name: &str) -> String {
    snap.repos
        .iter()
        .find(|r| r.name == name)
        .and_then(|r| r.root.clone())
        .unwrap_or_else(|| name.to_string())
}

impl Builder<'_> {
    fn filtering(&self) -> bool {
        !self.filter.is_empty()
    }

    fn hit(&self, text: &str) -> bool {
        text.to_lowercase().contains(&self.filter)
    }

    fn push(
        &mut self,
        key: String,
        parent: Option<&str>,
        depth: u16,
        kind: Kind,
        repo: Option<String>,
    ) {
        self.rows.push(Row {
            key,
            parent: parent.map(str::to_string),
            depth,
            kind,
            repo,
        });
    }

    fn session_hit(&self, s: &Session) -> bool {
        self.hit(&s.title)
            || self.hit(&s.harness)
            || self.hit(&s.detail)
            || self.hit(&s.last_prompt)
            || s.branch.as_deref().is_some_and(|b| self.hit(b))
            || s.repo.as_deref().is_some_and(|r| self.hit(r))
            || s.worktrees
                .iter()
                .any(|w| self.hit(&w.name) || w.branch.as_deref().is_some_and(|b| self.hit(b)))
    }

    /// Sessions of a group that stay under the filter; all of them when the group's own name matched.
    fn visible<'s>(&self, sessions: &'s [Session], group_hit: bool) -> Vec<&'s Session> {
        sessions
            .iter()
            .filter(|s| !self.filtering() || group_hit || self.session_hit(s))
            .collect()
    }

    fn sections(&mut self) {
        let snap = self.snap;
        for sec in &snap.sections {
            let group_hit = self.filtering() && self.hit(&sec.name);
            let vis = self.visible(&sec.sessions, group_hit);
            if self.filtering() && !group_hit && vis.is_empty() {
                continue;
            }
            let key = format!("section:{}", sec.name);
            let kind = Kind::Section {
                name: sec.name.clone(),
                folded: sec.folded,
                count: sec.sessions.len(),
            };
            self.push(key.clone(), None, 0, kind, None);
            if sec.folded && !self.filtering() {
                continue;
            }
            for s in vis {
                let repo = s.repo.as_deref().map(|r| repo_arg(snap, r));
                self.session(s, &key, 1, repo);
            }
        }
    }

    fn session(&mut self, s: &Session, parent: &str, depth: u16, repo: Option<String>) {
        let key = format!("session:{}", s.id);
        self.push(
            key.clone(),
            Some(parent),
            depth,
            Kind::Session(s.clone()),
            repo.clone(),
        );
        // Worktrees only when opened (T-9), or when the filter is looking for one.
        let filtered = self.filtering() && s.worktrees.iter().any(|w| self.hit(&w.name));
        if !s.expanded && !filtered {
            return;
        }
        for wt in &s.worktrees {
            let wkey = format!("wt:{}:{}", s.id, wt.path);
            let kind = Kind::Worktree {
                wt: wt.clone(),
                owner: Some(s.id.clone()),
            };
            self.push(wkey, Some(&key), depth + 1, kind, repo.clone());
        }
    }

    fn repos(&mut self) {
        let snap = self.snap;
        for repo in &snap.repos {
            let arg = repo.root.clone().unwrap_or_else(|| repo.name.clone());
            let group_hit = self.filtering() && self.hit(&repo.name);
            let sessions = self.visible(&repo.sessions, group_hit);
            let untracked = self.visible(&repo.untracked, group_hit);
            let idle: Vec<&Worktree> = repo
                .idle
                .iter()
                .filter(|w| !self.filtering() || group_hit || self.hit(&w.name))
                .collect();
            if self.filtering()
                && !group_hit
                && sessions.is_empty()
                && untracked.is_empty()
                && idle.is_empty()
            {
                continue;
            }
            let key = format!("repo:{arg}");
            let count = repo.sessions.len() + repo.untracked.len() + repo.idle.len();
            let kind = Kind::Repo {
                name: repo.name.clone(),
                folded: repo.folded,
                count,
            };
            self.push(key.clone(), None, 0, kind, Some(arg.clone()));
            if repo.folded && !self.filtering() {
                continue;
            }
            for s in sessions {
                self.session(s, &key, 1, Some(arg.clone()));
            }
            for s in untracked {
                let k = format!("untracked:{}", s.id);
                self.push(
                    k,
                    Some(&key),
                    1,
                    Kind::Untracked(s.clone()),
                    Some(arg.clone()),
                );
            }
            for w in idle {
                let k = format!("idle:{}", w.path);
                self.push(
                    k,
                    Some(&key),
                    1,
                    Kind::Worktree {
                        wt: w.clone(),
                        owner: None,
                    },
                    Some(arg.clone()),
                );
            }
        }
    }

    fn all(&mut self) {
        let snap = self.snap;
        self.push(
            "all".into(),
            None,
            0,
            Kind::AllHeader {
                folded: snap.all_sessions_folded,
            },
            None,
        );
        let Some(repos) = &snap.all_sessions else {
            return;
        };
        if snap.all_sessions_folded && !self.filtering() {
            return;
        }
        for repo in repos {
            let rhit = self.filtering() && self.hit(&repo.name);
            let key = format!("all:{}", repo.root);
            let wts: Vec<&HistoryWorktree> = repo
                .worktrees
                .iter()
                .filter(|w| !self.filtering() || rhit || self.history_worktree_hit(w))
                .collect();
            if self.filtering() && !rhit && wts.is_empty() {
                continue;
            }
            let kind = Kind::AllRepo {
                name: repo.name.clone(),
                live: repo.live,
                folded: repo.folded,
            };
            self.push(key.clone(), Some("all"), 1, kind, Some(repo.root.clone()));
            if repo.folded && !self.filtering() {
                continue;
            }
            for w in wts {
                self.all_worktree(w, &key, &repo.root, rhit);
            }
        }
    }

    fn history_worktree_hit(&self, w: &HistoryWorktree) -> bool {
        self.hit(&w.name) || w.conversations.iter().any(|c| self.hit(&c.title))
    }

    fn all_worktree(&mut self, w: &HistoryWorktree, parent: &str, root: &str, repo_hit: bool) {
        let key = format!("all:{root}:{}", w.path);
        let whit = self.filtering() && self.hit(&w.name);
        let kind = Kind::AllWorktree {
            wt: w.clone(),
            folded: w.folded,
        };
        self.push(key.clone(), Some(parent), 2, kind, Some(root.to_string()));
        if w.folded && !self.filtering() {
            return;
        }
        for c in &w.conversations {
            if self.filtering() && !repo_hit && !whit && !self.hit(&c.title) {
                continue;
            }
            let ck = format!("conv:{}:{}", c.harness, c.id);
            let kind = Kind::Conversation {
                conv: c.clone(),
                cwd: w.path.clone(),
            };
            self.push(ck, Some(&key), 3, kind, Some(root.to_string()));
        }
        if w.older > 0 && !self.filtering() {
            self.push(
                format!("older:{}", w.path),
                Some(&key),
                3,
                Kind::Older(w.older),
                None,
            );
        }
    }
}

/// Where the cursor goes after the rows changed (spec T-7): on the same row
/// by key; else on the header it hung under; else the nearest index.
pub fn locate(rows: &[Row], anchor: Option<&(String, Option<String>)>, old_index: usize) -> usize {
    if let Some((key, parent)) = anchor {
        if let Some(i) = rows.iter().position(|r| &r.key == key) {
            return i;
        }
        if let Some(i) = parent
            .as_ref()
            .and_then(|p| rows.iter().position(|r| &r.key == p))
        {
            return i;
        }
    }
    old_index.min(rows.len().saturating_sub(1))
}

/// Seconds as the time in state (spec T-2): s, m, h or d.
pub fn fmt_dur(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

/// The keys for the row under the cursor (spec SB-5, T-6), for the top line.
pub fn hint(kind: &Kind) -> String {
    let keys: &[&str] = match kind {
        Kind::Section { .. } => &["⏎ fold", "R rename", "d delete", "S new section"],
        Kind::Repo { .. } => &["⏎ fold", "n new worktree", "S new section"],
        Kind::Session(_) => &[
            "⏎ jump",
            "n new worktree",
            "s send notes",
            "m move",
            "X clean up",
        ],
        Kind::Untracked(_) => &["⏎ jump", "n new worktree"],
        Kind::Worktree { wt, owner } => {
            let mut v = vec!["⏎ review", "v side by side", "n new worktree"];
            if wt.pr.is_some() {
                v.push("o open PR");
            }
            v.push("y copy notes");
            if owner.is_none() {
                v.extend(["c start", "X clean up"]);
            }
            return finish(&v);
        }
        Kind::AllHeader { .. } | Kind::AllRepo { .. } => &["⏎ fold", "n new worktree"],
        Kind::AllWorktree { .. } => &["⏎ fold", "c start", "n new worktree"],
        Kind::Conversation { conv, .. } if conv.live.is_some() => &["⏎ jump"],
        Kind::Conversation { .. } => &["⏎ resume"],
        Kind::Older(_) => &[],
    };
    finish(keys)
}

fn finish(keys: &[&str]) -> String {
    let mut v: Vec<&str> = keys.to_vec();
    v.push("? help");
    v.join("  ")
}

#[cfg(test)]
pub mod fixtures {
    use crate::model::{How, Repo, Section, Session, Snapshot, State, Worktree};

    pub fn session(id: &str, title: &str, state: State) -> Session {
        Session {
            id: id.into(),
            harness: "claude".into(),
            state,
            title: title.into(),
            since: 100,
            cwd: "/w".into(),
            pane: Some("%1".into()),
            background: false,
            repo: Some("app".into()),
            worktrees: vec![],
            expanded: true,
            detail: String::new(),
            last_prompt: String::new(),
            branch: None,
        }
    }

    pub fn wt(name: &str) -> Worktree {
        Worktree {
            path: format!("/w/{name}"),
            name: name.into(),
            branch: Some(name.into()),
            how: How::Own,
            changes: true,
            pr: None,
            notes: 0,
            last_chat: None,
            last_harness: None,
            landed: false,
            added: None,
            removed: None,
        }
    }

    pub fn snapshot() -> Snapshot {
        let mut s1 = session("s1", "Fix login", State::Input);
        s1.worktrees = vec![wt("app.login")];
        Snapshot {
            default_harness: "claude".into(),
            installed: vec!["claude".into()],
            sections: vec![Section {
                name: "Focus".into(),
                folded: false,
                sessions: vec![session("s3", "Docs", State::Done)],
            }],
            repos: vec![Repo {
                name: "app".into(),
                root: Some("/r/app".into()),
                folded: false,
                sessions: vec![s1, session("s2", "Refactor", State::Working)],
                untracked: vec![session("u1", "", State::Untracked)],
                idle: vec![wt("app.old")],
            }],
            all_sessions_folded: true,
            ..Snapshot::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn keys(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.key.as_str()).collect()
    }

    #[test]
    fn a_collapsed_session_hides_its_worktrees_until_opened() {
        let mut snap = snapshot();
        for r in &mut snap.repos {
            for s in &mut r.sessions {
                s.expanded = false;
            }
        }
        let rows = build(&snap, "");
        assert!(!rows.iter().any(|r| r.key.starts_with("wt:")));
        let session = rows
            .iter()
            .find(|r| matches!(&r.kind, Kind::Session(s) if !s.worktrees.is_empty()))
            .expect("a session with worktrees");
        assert_eq!(session.fold(), Some((session.key.as_str(), true)));
    }

    #[test]
    fn order_is_sections_repos_all() {
        let rows = build(&snapshot(), "");
        assert_eq!(
            keys(&rows),
            [
                "section:Focus",
                "session:s3",
                "repo:/r/app",
                "session:s1",
                "wt:s1:/w/app.login",
                "session:s2",
                "untracked:u1",
                "idle:/w/app.old",
                "all"
            ]
        );
        assert_eq!(rows[3].parent.as_deref(), Some("repo:/r/app"));
        assert_eq!(rows[1].repo.as_deref(), Some("/r/app"));
    }

    #[test]
    fn folded_groups_hide_children() {
        let mut s = snapshot();
        s.sections[0].folded = true;
        s.repos[0].folded = true;
        assert_eq!(
            keys(&build(&s, "")),
            ["section:Focus", "repo:/r/app", "all"]
        );
    }

    #[test]
    fn filter_is_case_insensitive_and_keeps_headers() {
        let rows = build(&snapshot(), "REFAC");
        assert_eq!(keys(&rows), ["repo:/r/app", "session:s2", "all"]);
        let rows = build(&snapshot(), "old");
        assert_eq!(keys(&rows), ["repo:/r/app", "idle:/w/app.old", "all"]);
    }

    #[test]
    fn filter_finds_detail_prompt_and_branch() {
        let mut s = snapshot();
        s.repos[0].sessions[0].detail = "Needs permission to run cargo test".into();
        s.repos[0].sessions[0].last_prompt = "check the failing tests".into();
        s.repos[0].sessions[0].branch = Some("fix/flaky-test".into());
        for q in ["permission", "FAILING", "flaky"] {
            let rows = build(&s, q);
            let keys = keys(&rows);
            assert!(keys.contains(&"session:s1"), "{q}: {keys:?}");
        }
    }

    #[test]
    fn cursor_stays_on_its_row_by_key() {
        let before = build(&snapshot(), "");
        let anchor = (before[5].key.clone(), before[5].parent.clone());
        let mut s = snapshot();
        s.sections[0].sessions.clear();
        let after = build(&s, "");
        let i = locate(&after, Some(&anchor), 5);
        assert_eq!(after[i].key, "session:s2");
    }

    #[test]
    fn cursor_falls_back_to_the_header_then_the_index() {
        let before = build(&snapshot(), "");
        let anchor = (before[5].key.clone(), before[5].parent.clone());
        let mut s = snapshot();
        s.repos[0].sessions.retain(|x| x.id != "s2");
        let after = build(&s, "");
        assert_eq!(after[locate(&after, Some(&anchor), 5)].key, "repo:/r/app");
        assert_eq!(locate(&after, None, 99), after.len() - 1);
        assert_eq!(locate(&[], None, 3), 0);
    }

    #[test]
    fn durations_use_one_unit() {
        assert_eq!(fmt_dur(5), "5s");
        assert_eq!(fmt_dur(125), "2m");
        assert_eq!(fmt_dur(7300), "2h");
        assert_eq!(fmt_dur(6 * 86400), "6d");
        assert_eq!(fmt_dur(-4), "0s");
    }

    #[test]
    fn hints_follow_the_row() {
        let rows = build(&snapshot(), "");
        assert!(hint(&rows[1].kind).contains("s send notes"));
        assert!(hint(&rows[7].kind).contains("c start"));
        assert!(!hint(&rows[4].kind).contains("c start"));
    }
}
