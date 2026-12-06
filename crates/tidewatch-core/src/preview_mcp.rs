//! The `show_preview` tool of the Tidewatch MCP server: the agent shows the user a file or a page on
//! this machine in its tab's Preview pane, where the owner's own clicks open them too.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::events::TabEvent;
use crate::paths::home_dir;
use crate::preview_target::{Source, from_link};

pub const SHOW_TOOL: &str = "show_preview";

#[must_use]
pub fn tool_definition() -> Value {
    json!({
        "name": SHOW_TOOL,
        "description": "Show the user a file or a page in your tab's Preview pane, inside Tidewatch: a screenshot or other picture, SVG, markdown, a diff, text, HTML, PDF or an Office file, or a dev server running on this machine. Call it whenever you want the user to look at something, instead of `open`, Finder or a browser. Pages on the internet are not shown here: give their link in your reply.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "target": { "type": "string", "description": "An absolute path, ~/..., a file:// address, or an http(s) address on localhost or 127.0.0.1." },
            },
            "required": ["target"],
            "additionalProperties": false,
        },
    })
}

pub fn show(args: &Map<String, Value>, emit: &dyn Fn(TabEvent)) -> (String, bool) {
    let Some(target) = args.get("target").and_then(Value::as_str) else {
        return ("target must be a string: a path or a local address.".to_owned(), true);
    };
    match checked(target, home_dir().as_deref()) {
        Ok(source) => {
            emit(TabEvent::Preview { source });
            ("Shown in your tab's Preview pane.".to_owned(), false)
        }
        Err(why) => (why, true),
    }
}

fn checked(target: &str, home: Option<&Path>) -> Result<Source, String> {
    let Some(source) = from_link(target, home) else {
        let target = target.trim();
        return Err(if target.starts_with("http://") || target.starts_with("https://") {
            format!("{target} is not on this machine, so the preview does not open it.")
        } else {
            format!("{target} is not an absolute path, a file:// address or a local address.")
        });
    };
    match &source {
        Source::File(path) if !path.exists() => Err(format!("No file at {}.", path.display())),
        _ => Ok(source),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn call(target: &Value) -> ((String, bool), Vec<TabEvent>) {
        let seen = RefCell::new(Vec::new());
        let args = json!({ "target": target }).as_object().unwrap().clone();
        let out = show(&args, &|event| seen.borrow_mut().push(event));
        (out, seen.into_inner())
    }

    #[test]
    fn a_file_on_disk_and_a_local_page_are_shown_in_the_tab() {
        let dir = tempfile::tempdir().unwrap();
        let shot = dir.path().join("shot one.png");
        std::fs::write(&shot, b"png").unwrap();
        let cases = [
            (json!(shot.to_string_lossy()), Source::File(shot.clone())),
            (json!(format!("file://{}", shot.display()).replace(' ', "%20")), Source::File(shot)),
            (json!("http://localhost:5173/"), Source::Url("http://localhost:5173/".into())),
        ];
        for (target, want) in cases {
            let ((text, is_error), events) = call(&target);
            assert!(!is_error, "{target}: {text}");
            let [TabEvent::Preview { source }] = events.as_slice() else { panic!("{events:?}") };
            assert_eq!(*source, want, "{target}");
        }
    }

    #[test]
    fn what_cannot_be_shown_is_an_error_that_says_why_and_shows_nothing() {
        let cases = [
            (json!("https://github.com/acme/app/pull/3"), "is not on this machine"),
            (json!("docs/shot.png"), "is not an absolute path"),
            (json!("/no/such/file.png"), "No file at /no/such/file.png."),
            (json!(5), "target must be a string"),
        ];
        for (target, want) in cases {
            let ((text, is_error), events) = call(&target);
            assert!(is_error, "{target}");
            assert!(text.contains(want), "{target}: {text}");
            assert!(events.is_empty(), "{target}");
        }
    }

    #[test]
    fn a_home_path_is_read_under_home() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("a.md"), "# a").unwrap();
        assert_eq!(
            checked("~/a.md", Some(home.path())),
            Ok(Source::File(home.path().join("a.md")))
        );
        assert!(checked("~/a.md", None).is_err());
    }
}
