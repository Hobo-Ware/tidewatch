//! What the preview can open (pure): a `Source` read from a link, a path or a tool call. A file
//! anywhere on disk or a web address on this machine; other web addresses stay with the browser.

use std::path::{Path, PathBuf};

/// What a preview shows: a file, or a web address on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    File(PathBuf),
    Url(String),
}

/// A link target the preview opens: a `file://` address, an absolute path, `~/...` under `home`,
/// or an `http(s)` address on this machine (a dev server). Other web addresses stay with the
/// browser.
#[must_use]
pub fn from_link(target: &str, home: Option<&Path>) -> Option<Source> {
    let target = target.trim();
    if let Some(rest) = target.strip_prefix("file://") {
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        let path = path.split(['?', '#']).next().unwrap_or(path);
        return path.starts_with('/').then(|| Source::File(PathBuf::from(percent_decode(path))));
    }
    if target.starts_with('/') {
        return Some(Source::File(PathBuf::from(target)));
    }
    if let Some(rest) = target.strip_prefix("~/") {
        return home.map(|home| Source::File(home.join(rest)));
    }
    let rest = target.strip_prefix("http://").or_else(|| target.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = match authority.rfind(':') {
        Some(colon) if !authority.ends_with(']') => &authority[..colon],
        _ => authority,
    };
    is_local_host(host).then(|| Source::Url(target.to_owned()))
}

fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> Source {
        Source::File(PathBuf::from(path))
    }

    #[test]
    fn links_to_local_files_and_dev_servers_open_in_the_preview_and_others_do_not() {
        let home = Path::new("/Users/me");
        let cases = [
            ("file:///Users/me/out/report.html", Some(file("/Users/me/out/report.html"))),
            ("file://localhost/tmp/a.md", Some(file("/tmp/a.md"))),
            ("file:///tmp/My%20Report.pdf", Some(file("/tmp/My Report.pdf"))),
            ("file:///tmp/a.html#top", Some(file("/tmp/a.html"))),
            ("file://server/share/a.md", None),
            ("/tmp/shot.png", Some(file("/tmp/shot.png"))),
            ("~/Documents/x.svg", Some(file("/Users/me/Documents/x.svg"))),
            ("http://localhost:3000", Some(Source::Url("http://localhost:3000".into()))),
            ("http://127.0.0.1:8080/app", Some(Source::Url("http://127.0.0.1:8080/app".into()))),
            ("https://0.0.0.0:4433/", Some(Source::Url("https://0.0.0.0:4433/".into()))),
            ("http://[::1]:9000/", Some(Source::Url("http://[::1]:9000/".into()))),
            ("http://localhost", Some(Source::Url("http://localhost".into()))),
            ("https://github.com/acme/app/pull/3", None),
            ("http://localhost.evil.com/", None),
            ("mailto:a@b.c", None),
            ("src/main.rs", None),
            ("", None),
        ];
        for (target, want) in cases {
            assert_eq!(from_link(target, Some(home)), want, "{target}");
        }
        assert_eq!(from_link("~/x.md", None), None);
    }

    #[test]
    fn a_broken_escape_is_kept_as_written() {
        assert_eq!(from_link("file:///tmp/100%.txt", None), Some(file("/tmp/100%.txt")));
        assert_eq!(from_link("file:///tmp/a%zz", None), Some(file("/tmp/a%zz")));
    }
}
