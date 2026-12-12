//! The tab's name, the `name` argument of `update_progress`: an agent names its tab with a short
//! kebab-case name for its task. The name is what every tab label shows; the worktree and branch
//! keep theirs.

use serde_json::{Value, json};

use crate::branch_name;

pub const MAX_CHARS: usize = 30;
pub const MIN_WORDS: usize = 2;
pub const MAX_WORDS: usize = 4;

const RULE: &str = "2 to 4 lowercase words joined by single hyphens (letters and digits only), at most 30 characters, for example `fix-https-validation`";

#[must_use]
pub fn schema() -> Value {
    json!({
        "type": "string",
        "description": format!("Your tab's name, needed once, with the first report; again only if the task changes: {RULE}."),
    })
}

/// The problems with `name` as a tab name, empty when it is one.
#[must_use]
pub fn problems(name: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if name.is_empty() {
        return vec!["name must not be empty".to_owned()];
    }
    if name.chars().count() > MAX_CHARS {
        problems.push(format!("name must be at most {MAX_CHARS} characters"));
    }
    if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        problems.push("name may only have lowercase ascii letters, digits and hyphens".to_owned());
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        problems.push("name must not start or end with a hyphen or have two in a row".to_owned());
    } else {
        let words = name.split('-').count();
        if !(MIN_WORDS..=MAX_WORDS).contains(&words) {
            problems.push(format!("name must be {MIN_WORDS} to {MAX_WORDS} words, not {words}"));
        }
    }
    if let Err(problem) = branch_name::check(name)
        && problems.is_empty()
    {
        problems.push(problem.message());
    }
    problems
}

/// The trimmed name, or one line that says what to fix and the rule.
pub fn check(given: &Value) -> Result<String, String> {
    let Some(name) = given.as_str().map(str::trim) else {
        return Err(format!("name must be a string: {RULE}"));
    };
    let found = problems(name);
    if found.is_empty() {
        Ok(name.to_owned())
    } else {
        Err(format!("{}: {RULE}", found.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_good_name_passes_and_is_kept_trimmed() {
        let good = [
            "fix-https-validation",
            "my-super-feature",
            "retry-sync",
            "bump-vite-6-3",
            "a1-b2",
            "abcdefghijklmnopqrstuvwxyz-abc",
        ];
        for name in good {
            assert_eq!(check(&json!(format!("  {name} "))), Ok(name.to_owned()));
        }
    }

    #[test]
    fn every_bad_name_is_one_line_with_the_problem_and_the_rule() {
        let cases = [
            (json!(4), "name must be a string"),
            (json!("   "), "name must not be empty"),
            (json!("feature"), "2 to 4 words, not 1"),
            (json!("one-two-three-four-five"), "2 to 4 words, not 5"),
            (json!("Fix-Login"), "lowercase ascii letters, digits and hyphens"),
            (json!("fix login"), "lowercase ascii letters, digits and hyphens"),
            (json!("fix_login"), "lowercase ascii letters, digits and hyphens"),
            (json!("fix/login"), "lowercase ascii letters, digits and hyphens"),
            (json!("caf\u{e9}-login"), "lowercase ascii letters, digits and hyphens"),
            (json!("-fix-login"), "start or end with a hyphen"),
            (json!("fix-login-"), "start or end with a hyphen"),
            (json!("fix--login"), "two in a row"),
            (json!("abcdefghijklmnopqrstuvwxyz-abcd"), "at most 30 characters"),
        ];
        for (value, want) in cases {
            let said = check(&value).unwrap_err();
            assert!(said.contains(want), "{value}: {said}");
            assert!(said.contains("`fix-https-validation`"), "{value}: {said}");
            assert_eq!(said.lines().count(), 1, "{value}: {said}");
        }
    }

    #[test]
    fn a_name_that_passes_is_always_a_valid_branch_segment() {
        for name in ["ab-cd", "a-b", "x1-y2-z3-w4", "fix-lock"] {
            assert_eq!(problems(name), Vec::<String>::new(), "{name}");
            assert_eq!(branch_name::check(name), Ok(()), "{name}");
        }
    }
}
