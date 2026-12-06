//! What the preview shows and how (pure, table-tested): a `Source` (a file or a web address), the
//! `Renderer` that draws it on this platform, and the sources other parts of the app hand it: a
//! file chip, a link in the chat, a service's printed port.

use std::path::Path;

pub(crate) use tidewatch_core::preview_target::{Source, from_link};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Renderer {
    Image,
    Svg,
    Markdown,
    Diff,
    Text,
    Web,
    QuickLook,
    /// No renderer in the window on this platform: the system's own app opens it.
    External,
}

impl Renderer {
    /// Drawn by a system view over the window, not by egui.
    pub(crate) fn is_native_child(self) -> bool {
        matches!(self, Self::Web | Self::QuickLook)
    }

    /// What the header tag calls it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Svg => "SVG",
            Self::Markdown => "Markdown",
            Self::Diff => "Diff",
            Self::Text => "Text",
            Self::Web => "Web",
            Self::QuickLook => "Quick Look",
            Self::External => "Outside",
        }
    }
}

/// The renderers the platform has besides the native egui ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Platform {
    pub(crate) web: bool,
    pub(crate) quick_look: bool,
}

impl Platform {
    /// The web view and Quick Look are built for macOS only (`preview_child.rs`).
    pub(crate) const fn current() -> Self {
        let mac = cfg!(target_os = "macos");
        Self { web: mac, quick_look: mac }
    }
}

const IMAGE: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const MARKDOWN: [&str; 3] = ["md", "markdown", "mdown"];
const DIFF: [&str; 2] = ["diff", "patch"];
const WEB: [&str; 3] = ["html", "htm", "xhtml"];
const QUICK_LOOK: [&str; 21] = [
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "key", "pages", "numbers", "rtf", "odt",
    "ods", "odp", "gif", "heic", "tif", "tiff", "bmp", "mov", "mp4",
];

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase)
}

/// Which renderer draws `source`. A file goes by its extension (any other file is read as text,
/// and the loader tells a folder or a binary file apart); an address is a web page.
pub(crate) fn renderer_for(source: &Source, platform: Platform) -> Renderer {
    let web = if platform.web { Renderer::Web } else { Renderer::External };
    let path = match source {
        Source::Url(_) => return web,
        Source::File(path) => path,
    };
    let Some(ext) = extension(path) else { return Renderer::Text };
    let is = |list: &[&str]| list.contains(&ext.as_str());
    if is(&IMAGE) {
        Renderer::Image
    } else if ext == "svg" {
        Renderer::Svg
    } else if is(&MARKDOWN) {
        Renderer::Markdown
    } else if is(&DIFF) {
        Renderer::Diff
    } else if is(&WEB) {
        web
    } else if is(&QUICK_LOOK) {
        if platform.quick_look { Renderer::QuickLook } else { Renderer::External }
    } else {
        Renderer::Text
    }
}

/// The page a service serves on `port`.
pub(crate) fn from_port(port: u16) -> Source {
    Source::Url(format!("http://localhost:{port}/"))
}

/// The address a web view loads for `source`.
pub(crate) fn web_address(source: &Source) -> String {
    match source {
        Source::Url(url) => url.clone(),
        Source::File(path) => format!("file://{}", percent_encode(&path.to_string_lossy())),
    }
}

/// The header's text: the folder (dimmed, `~` for home) and the name; an address has no folder.
pub(crate) fn title(source: &Source, home: Option<&Path>) -> (String, String) {
    match source {
        Source::Url(url) => {
            let bare = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"));
            (String::new(), bare.unwrap_or(url).trim_end_matches('/').to_owned())
        }
        Source::File(path) => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            let dir = path.parent().map_or_else(String::new, |dir| {
                format!("{}/", tidewatch_core::folder_repos::tilde(dir, home))
            });
            (dir, name)
        }
    }
}

fn percent_encode(path: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const MAC: Platform = Platform { web: true, quick_look: true };
    const LINUX: Platform = Platform { web: false, quick_look: false };

    fn file(path: &str) -> Source {
        Source::File(PathBuf::from(path))
    }

    #[test]
    fn each_kind_of_file_and_address_gets_its_renderer_on_each_platform() {
        let cases = [
            (file("/r/shot.png"), Renderer::Image, Renderer::Image),
            (file("/r/PHOTO.JPG"), Renderer::Image, Renderer::Image),
            (file("/r/a.webp"), Renderer::Image, Renderer::Image),
            (file("/r/logo.svg"), Renderer::Svg, Renderer::Svg),
            (file("/r/README.md"), Renderer::Markdown, Renderer::Markdown),
            (file("/r/fix.patch"), Renderer::Diff, Renderer::Diff),
            (file("/r/a.diff"), Renderer::Diff, Renderer::Diff),
            (file("/r/src/main.rs"), Renderer::Text, Renderer::Text),
            (file("/r/Makefile"), Renderer::Text, Renderer::Text),
            (file("/r/data.csv"), Renderer::Text, Renderer::Text),
            (file("/r/site/index.html"), Renderer::Web, Renderer::External),
            (file("/r/a.HTM"), Renderer::Web, Renderer::External),
            (file("/r/report.pdf"), Renderer::QuickLook, Renderer::External),
            (file("/r/plan.docx"), Renderer::QuickLook, Renderer::External),
            (file("/r/sheet.xlsx"), Renderer::QuickLook, Renderer::External),
            (file("/r/talk.key"), Renderer::QuickLook, Renderer::External),
            (file("/r/anim.gif"), Renderer::QuickLook, Renderer::External),
            (Source::Url("http://localhost:5173/".into()), Renderer::Web, Renderer::External),
        ];
        for (source, mac, linux) in cases {
            assert_eq!(renderer_for(&source, MAC), mac, "{source:?} on macOS");
            assert_eq!(renderer_for(&source, LINUX), linux, "{source:?} on Linux");
        }
    }

    #[test]
    fn only_web_and_quick_look_are_drawn_by_a_system_view() {
        let native: Vec<Renderer> = [
            Renderer::Image,
            Renderer::Svg,
            Renderer::Markdown,
            Renderer::Diff,
            Renderer::Text,
            Renderer::Web,
            Renderer::QuickLook,
            Renderer::External,
        ]
        .into_iter()
        .filter(|renderer| renderer.is_native_child())
        .collect();
        assert_eq!(native, [Renderer::Web, Renderer::QuickLook]);
    }

    #[test]
    fn a_printed_port_is_its_local_page() {
        assert_eq!(from_port(5173), Source::Url("http://localhost:5173/".into()));
    }

    #[test]
    fn a_file_address_survives_spaces_and_unicode_both_ways() {
        let source = file("/tmp/My Report (v2)/r\u{e9}sum\u{e9}.html");
        let address = web_address(&source);
        assert_eq!(address, "file:///tmp/My%20Report%20%28v2%29/r%C3%A9sum%C3%A9.html");
        assert_eq!(from_link(&address, None), Some(source));
        let url = Source::Url("http://localhost:3000/a?b=1".into());
        assert_eq!(web_address(&url), "http://localhost:3000/a?b=1");
    }

    #[test]
    fn the_title_dims_the_folder_and_shortens_home() {
        let home = Path::new("/Users/me");
        assert_eq!(
            title(&file("/Users/me/repo/docs/a.md"), Some(home)),
            ("~/repo/docs/".to_owned(), "a.md".to_owned())
        );
        assert_eq!(title(&file("/tmp/x.png"), None), ("/tmp/".to_owned(), "x.png".to_owned()));
        assert_eq!(
            title(&Source::Url("http://localhost:5173/".into()), None),
            (String::new(), "localhost:5173".to_owned())
        );
    }
}
