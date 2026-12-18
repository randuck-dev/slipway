//! `slipway parse diff` (spec R-2): unified git diff → files, hunks, lines.
use serde::{Deserialize, Serialize};

/// One line of a hunk (spec R-2): kind is "+", "-" or " ".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: String,
    pub added: u32,
    pub removed: u32,
    pub hunks: Vec<Hunk>,
}

/// A file being parsed, with the facts its header lines gave.
struct Builder {
    path: String,
    old_path: Option<String>,
    is_new: bool,
    is_deleted: bool,
    renamed: bool,
    hunks: Vec<Hunk>,
}

impl Builder {
    fn finish(self) -> FileDiff {
        let (mut added, mut removed) = (0, 0);
        for l in self.hunks.iter().flat_map(|h| &h.lines) {
            match l.kind.as_str() {
                "+" => added += 1,
                "-" => removed += 1,
                _ => {}
            }
        }
        let status = if self.renamed {
            "R"
        } else if self.is_new {
            "A"
        } else if self.is_deleted {
            "D"
        } else {
            "M"
        };
        FileDiff {
            path: self.path,
            old_path: if self.renamed { self.old_path } else { None },
            status: status.to_string(),
            added,
            removed,
            hunks: self.hunks,
        }
    }
}

/// Lines still to read in the current hunk, and the next line numbers.
struct Cursor {
    old_left: u32,
    new_left: u32,
    old: u32,
    new: u32,
}

/// Decodes a C-quoted path body (git's core.quotePath): escapes and octal bytes.
fn unquote_bytes(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' || i + 1 >= b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        i += 1;
        match b[i] {
            b'0'..=b'7' => {
                let mut v: u32 = 0;
                let mut n = 0;
                while n < 3 && i < b.len() && (b'0'..=b'7').contains(&b[i]) {
                    v = v * 8 + u32::from(b[i] - b'0');
                    i += 1;
                    n += 1;
                }
                out.push((v & 0xff) as u8);
                continue;
            }
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads one path token (quoted or bare to the end); returns (path, rest after a space).
fn take_quoted(s: &str) -> Option<(String, &str)> {
    let body = s.strip_prefix('"')?;
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => {
                let rest = body.get(i + 1..)?;
                return Some((
                    unquote_bytes(&body[..i]),
                    rest.strip_prefix(' ').unwrap_or(rest),
                ));
            }
            _ => i += 1,
        }
    }
    None
}

fn unquote(s: &str) -> String {
    take_quoted(s).map_or_else(|| s.to_string(), |(p, _)| p)
}

fn strip_ab<'a>(p: &'a str, prefix: &str) -> Option<&'a str> {
    p.strip_prefix(prefix)
}

/// The new path from a `diff --git` header, with or without a/ b/ prefixes.
fn header_path(rest: &str) -> String {
    if rest.starts_with('"') {
        if let Some((_, right)) = take_quoted(rest) {
            return strip_ab(&unquote(right), "b/").map_or_else(|| unquote(right), str::to_string);
        }
    } else if rest.ends_with('"')
        && let Some(i) = rest.rfind(" \"")
    {
        let right = unquote(&rest[i + 1..]);
        return strip_ab(&right, "b/").map_or_else(|| right.clone(), str::to_string);
    }
    for (i, _) in rest.match_indices(' ') {
        let (l, r) = (&rest[..i], &rest[i + 1..]);
        if l == r {
            return r.to_string();
        }
        if let (Some(a), Some(b)) = (strip_ab(l, "a/"), strip_ab(r, "b/"))
            && a == b
        {
            return b.to_string();
        }
    }
    let r = rest.split_once(' ').map_or(rest, |(_, r)| r);
    strip_ab(r, "b/").unwrap_or(r).to_string()
}

fn parse_count(s: &str) -> Option<(u32, u32)> {
    let s = s.get(1..)?;
    match s.split_once(',') {
        Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
        None => Some((s.parse().ok()?, 1)),
    }
}

/// Parses `@@ -a[,b] +c[,d] @@`.
fn parse_hunk_header(line: &str) -> Option<(Hunk, Cursor)> {
    let rest = line.strip_prefix("@@ ")?;
    let mut parts = rest.split(' ');
    let (os, oc) = parse_count(parts.next()?)?;
    let (ns, nc) = parse_count(parts.next()?)?;
    let hunk = Hunk {
        old_start: os,
        new_start: ns,
        lines: Vec::new(),
    };
    let cur = Cursor {
        old_left: oc,
        new_left: nc,
        old: os,
        new: ns,
    };
    Some((hunk, cur))
}

/// Adds a body line to the hunk if it belongs to it; false ends the hunk.
fn hunk_line(hunk: &mut Hunk, cur: &mut Cursor, line: &str) -> bool {
    let (kind, text) = match line.chars().next() {
        Some(' ') => (" ", &line[1..]),
        None => (" ", ""),
        Some('-') => ("-", &line[1..]),
        Some('+') => ("+", &line[1..]),
        Some('\\') => return true,
        _ => return false,
    };
    let has_old = kind != "+";
    let has_new = kind != "-";
    if (has_old && cur.old_left == 0) || (has_new && cur.new_left == 0) {
        return false;
    }
    let mut l = Line {
        kind: kind.to_string(),
        old: None,
        new: None,
        text: text.to_string(),
    };
    if has_old {
        l.old = Some(cur.old);
        cur.old += 1;
        cur.old_left -= 1;
    }
    if has_new {
        l.new = Some(cur.new);
        cur.new += 1;
        cur.new_left -= 1;
    }
    hunk.hunks_push(l);
    true
}

impl Hunk {
    fn hunks_push(&mut self, l: Line) {
        self.lines.push(l);
    }
}

/// Parses `git diff` output (spec R-2). Hunk bodies are counted by the @@ header
/// (a missing count is 1), so body lines like "-- x" or "++ x" are content (GAP-3).
pub fn parse_diff(text: &str) -> Vec<FileDiff> {
    let mut files = Vec::new();
    let mut file: Option<Builder> = None;
    let mut open: Option<(Hunk, Cursor)> = None;
    for line in text.lines() {
        if let Some((hunk, cur)) = open.as_mut() {
            if (cur.old_left > 0 || cur.new_left > 0) && hunk_line(hunk, cur, line) {
                continue;
            }
            if cur.old_left == 0 && cur.new_left == 0 && line.starts_with('\\') {
                continue;
            }
            if let (Some((h, _)), Some(f)) = (open.take(), file.as_mut()) {
                f.hunks.push(h);
            }
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            files.extend(file.take().map(Builder::finish));
            file = Some(Builder {
                path: header_path(rest),
                old_path: None,
                is_new: false,
                is_deleted: false,
                renamed: false,
                hunks: Vec::new(),
            });
        } else if line.starts_with("@@ ") {
            open = parse_hunk_header(line);
        } else if let Some(f) = file.as_mut() {
            header_line(f, line);
        }
    }
    if let (Some((h, _)), Some(f)) = (open, file.as_mut()) {
        f.hunks.push(h);
    }
    files.extend(file.map(Builder::finish));
    files
}

/// Extended header lines between `diff --git` and the first hunk.
fn header_line(f: &mut Builder, line: &str) {
    if line.starts_with("new file mode") || line == "--- /dev/null" {
        f.is_new = true;
    } else if line.starts_with("deleted file mode") || line == "+++ /dev/null" {
        f.is_deleted = true;
    } else if let Some(p) = line.strip_prefix("rename from ") {
        f.old_path = Some(unquote(p));
        f.renamed = true;
    } else if let Some(p) = line.strip_prefix("rename to ") {
        f.path = unquote(p);
        f.renamed = true;
    }
}

/// `slipway parse diff` (spec R-2).
pub fn cmd_parse(stdin: &str) -> i32 {
    match serde_json::to_string_pretty(&parse_diff(stdin)) {
        Ok(s) => {
            println!("{s}");
            0
        }
        Err(e) => {
            eprintln!("slipway parse diff: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(d: &str) -> Vec<(String, String)> {
        parse_diff(d)
            .into_iter()
            .map(|f| (f.path, f.status))
            .collect()
    }

    #[test]
    fn spaces_in_names() {
        let d = "diff --git a/my file.txt b/my file.txt\nindex 1..2 100644\n--- a/my file.txt\n+++ b/my file.txt\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(paths(d), [("my file.txt".into(), "M".into())]);
    }

    #[test]
    fn quoted_octal_decodes_utf8() {
        assert_eq!(unquote("\"caf\\303\\251\\t.txt\""), "café\t.txt");
    }

    #[test]
    fn quoted_with_prefix() {
        assert_eq!(header_path("\"a/x\\\"y\" \"b/x\\\"y\""), "x\"y");
    }

    #[test]
    fn mode_only_change_has_no_hunks() {
        let d = "diff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n";
        let f = parse_diff(d);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].status.as_str(), f[0].hunks.len()), ("M", 0));
    }

    #[test]
    fn binary_file_has_no_hunks() {
        let d = "diff --git a/i.png b/i.png\nnew file mode 100644\nBinary files /dev/null and b/i.png differ\n";
        let f = parse_diff(d);
        assert_eq!((f[0].status.as_str(), f[0].hunks.len()), ("A", 0));
    }

    #[test]
    fn no_newline_marker_is_skipped() {
        let d = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n";
        let f = parse_diff(d);
        assert_eq!(f[0].hunks[0].lines.len(), 2);
        assert_eq!((f[0].added, f[0].removed), (1, 1));
    }

    #[test]
    fn two_hunks_and_missing_count() {
        let d = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n@@ -9 +9 @@\n-x\n+y\n";
        let f = parse_diff(d);
        assert_eq!(f[0].hunks.len(), 2);
        assert_eq!(f[0].hunks[1].old_start, 9);
    }

    #[test]
    fn empty_input() {
        assert!(parse_diff("").is_empty());
    }
}
