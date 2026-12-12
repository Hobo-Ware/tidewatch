//! The open pull requests and issues of a repo, as the New agent sheet lists them to start from.
//!
//! Both functions run `gh` and block: call them from a background thread.

use std::path::Path;

use serde::Deserialize;

use crate::tools::{GhError, Tools, run_gh};

const LIMIT: &str = "50";

/// One open pull request or issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// The branch a pull request changes, when it lives in this repo; a fork's is not on `origin`.
    pub branch: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    head_ref_name: Option<String>,
    #[serde(default)]
    is_cross_repository: bool,
}

fn parse(json: &str) -> Result<Vec<Listed>, GhError> {
    let raw: Vec<Raw> = serde_json::from_str(json)
        .map_err(|e| GhError::Failed(format!("gh sent a list Tidewatch cannot read: {e}")))?;
    Ok(raw
        .into_iter()
        .map(|raw| Listed {
            number: raw.number,
            title: raw.title,
            url: raw.url,
            branch: raw.head_ref_name.filter(|name| !raw.is_cross_repository && !name.is_empty()),
        })
        .collect())
}

pub fn pulls(tools: &Tools, repo: &Path) -> Result<Vec<Listed>, GhError> {
    let fields = "number,title,url,headRefName,isCrossRepository";
    parse(&run_gh(tools, repo, &["pr", "list", "--json", fields, "--limit", LIMIT])?)
}

pub fn issues(tools: &Tools, repo: &Path) -> Result<Vec<Listed>, GhError> {
    parse(&run_gh(tools, repo, &["issue", "list", "--json", "number,title,url", "--limit", LIMIT])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_of_this_repo_names_its_branch_and_a_forks_does_not() {
        let json = r#"[
            {"number":9,"title":"Totals","url":"u9","headRefName":"totals","isCrossRepository":false},
            {"number":8,"title":"Typo","url":"u8","headRefName":"main","isCrossRepository":true}
        ]"#;
        let listed = parse(json).unwrap();
        assert_eq!(listed[0].branch.as_deref(), Some("totals"));
        assert_eq!((listed[1].number, listed[1].branch.as_deref()), (8, None));
    }

    #[test]
    fn an_issue_has_no_branch_and_an_unreadable_answer_is_an_error() {
        let listed = parse(r#"[{"number":3,"title":"Slow","url":"u3"}]"#).unwrap();
        let want = Listed { number: 3, title: "Slow".into(), url: "u3".into(), branch: None };
        assert_eq!(listed, [want]);
        assert_eq!(parse("[]").unwrap(), Vec::<Listed>::new());
        assert!(matches!(parse("no"), Err(GhError::Failed(_))));
    }
}
