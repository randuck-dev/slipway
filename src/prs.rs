//! `atlas parse prs` (spec T-4, T-5): gh pr list JSON → PR kind and CI.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// One pull request as the sidebar shows it (spec T-5). Key order matters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    pub branch: String,
    pub number: u64,
    pub url: String,
    pub kind: String,
    pub ci: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPr {
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    number: u64,
    #[serde(default)]
    url: String,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    is_draft: Option<bool>,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    status_check_rollup: Option<Vec<RawCheck>>,
}

#[derive(Deserialize)]
struct RawCheck {
    #[serde(rename = "__typename", default)]
    typename: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

/// Arguments for `gh` that list a repo's PRs (spec T-4, T-5); the caller adds `-R`.
#[expect(dead_code, reason = "used by the server, wave 2")]
pub fn gh_args() -> Vec<String> {
    [
        "pr",
        "list",
        "--state",
        "all",
        "--limit",
        "200",
        "--json",
        "headRefName,number,url,state,isDraft,reviewDecision,statusCheckRollup",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Parses `gh pr list --json …` output; the first PR per branch wins (spec T-5).
pub fn parse_prs(json: &str) -> Result<Vec<Pr>, String> {
    let raw: Vec<RawPr> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for pr in raw {
        if !seen.insert(pr.head_ref_name.clone()) {
            continue;
        }
        out.push(Pr {
            kind: kind(&pr).to_string(),
            ci: ci(pr.status_check_rollup.as_deref().unwrap_or(&[])).to_string(),
            branch: pr.head_ref_name,
            number: pr.number,
            url: pr.url,
        });
    }
    Ok(out)
}

/// PR kind (spec T-4): merged, closed, draft, approved, changes_requested, in_review.
fn kind(pr: &RawPr) -> &'static str {
    match pr.state.as_deref() {
        Some("MERGED") => return "merged",
        Some("CLOSED") => return "closed",
        _ => {}
    }
    if pr.is_draft == Some(true) {
        return "draft";
    }
    match pr.review_decision.as_deref() {
        Some("APPROVED") => "approved",
        Some("CHANGES_REQUESTED") => "changes_requested",
        _ => "in_review",
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Outcome {
    Pass,
    Fail,
    Pending,
}

fn check_outcome(c: &RawCheck) -> Outcome {
    if c.typename.as_deref() == Some("StatusContext") {
        return match c.state.as_deref() {
            Some("SUCCESS") => Outcome::Pass,
            Some("FAILURE" | "ERROR") => Outcome::Fail,
            _ => Outcome::Pending,
        };
    }
    if c.status.as_deref() != Some("COMPLETED") {
        return Outcome::Pending;
    }
    match c.conclusion.as_deref() {
        Some("SUCCESS" | "NEUTRAL" | "SKIPPED") => Outcome::Pass,
        Some(
            "FAILURE" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" | "STALE",
        ) => Outcome::Fail,
        _ => Outcome::Pending,
    }
}

/// CI summary (spec T-4): failing over pending over passing; none without checks.
fn ci(checks: &[RawCheck]) -> &'static str {
    let outcomes: Vec<Outcome> = checks.iter().map(check_outcome).collect();
    if outcomes.contains(&Outcome::Fail) {
        "failing"
    } else if outcomes.contains(&Outcome::Pending) {
        "pending"
    } else if outcomes.is_empty() {
        "none"
    } else {
        "passing"
    }
}

/// `atlas parse prs` (spec T-5).
pub fn cmd_parse(stdin: &str) -> i32 {
    match parse_prs(stdin) {
        Ok(prs) => match serde_json::to_string_pretty(&prs) {
            Ok(s) => {
                println!("{s}");
                0
            }
            Err(e) => {
                eprintln!("atlas parse prs: {e}");
                1
            }
        },
        Err(e) => {
            eprintln!("atlas parse prs: invalid input: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(extra: &str) -> Vec<Pr> {
        parse_prs(&format!(
            r#"[{{"headRefName":"b","number":1,"url":"u",{extra}}}]"#
        ))
        .unwrap()
    }

    #[test]
    fn merged_beats_draft() {
        assert_eq!(one(r#""state":"MERGED","isDraft":true"#)[0].kind, "merged");
    }

    #[test]
    fn missing_fields_default() {
        let p = &one(r#""state":"OPEN""#)[0];
        assert_eq!((p.kind.as_str(), p.ci.as_str()), ("in_review", "none"));
    }

    #[test]
    fn null_rollup_and_decision() {
        let p = &one(r#""state":"OPEN","reviewDecision":null,"statusCheckRollup":null"#)[0];
        assert_eq!(p.ci, "none");
    }

    #[test]
    fn pending_status_context() {
        let p = &one(
            r#""state":"OPEN","statusCheckRollup":[{"__typename":"StatusContext","state":"EXPECTED"}]"#,
        )[0];
        assert_eq!(p.ci, "pending");
    }

    #[test]
    fn invalid_is_error() {
        assert!(parse_prs("nope").is_err());
    }

    #[test]
    fn gh_args_limit() {
        assert!(gh_args().contains(&"200".to_string()));
    }
}
