//! Reads what a native preview draws, on a job thread (`preview_glue.rs` runs it): a picture
//! decoded or an SVG rasterized and fitted under `MAX_SIDE`, a markdown file's text, or a text or
//! diff file's lines, cut at `MAX_TEXT_BYTES`. A folder, a binary file and an unreadable one come
//! back as such, so the view can say so.

use std::io::Read;
use std::path::Path;

use egui::ColorImage;

use crate::preview_model::Renderer;

pub(crate) const MAX_SIDE: u32 = 4096;
const SVG_SIDE: f32 = 2048.0;
const SVG_MAX_SCALE: f32 = 4.0;
pub(crate) const MAX_TEXT_BYTES: u64 = 1 << 20;
const MAX_IMAGE_BYTES: u64 = 64 << 20;
const SNIFF_BYTES: usize = 8192;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Loaded {
    /// `natural` is the picture's own size in pixels; `image` may be smaller.
    Picture {
        image: ColorImage,
        natural: [usize; 2],
    },
    Markdown(String),
    Lines {
        lines: Vec<String>,
        cut: bool,
    },
    Folder,
    Binary,
    Failed(String),
}

/// What `renderer` needs from the file at `path`. Blocking: never call it on the UI thread.
pub(crate) fn load(path: &Path, renderer: Renderer) -> Loaded {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) => return Loaded::Failed(reason(&error)),
    };
    if meta.is_dir() {
        return Loaded::Folder;
    }
    match renderer {
        Renderer::Image => picture(path, meta.len()),
        Renderer::Svg => svg(path, meta.len()),
        Renderer::Markdown => match text(path) {
            Ok((text, _)) if is_binary(text.as_bytes()) => Loaded::Binary,
            Ok((text, _)) => Loaded::Markdown(text),
            Err(failed) => failed,
        },
        Renderer::Diff | Renderer::Text => match text(path) {
            Ok((text, _)) if is_binary(text.as_bytes()) => Loaded::Binary,
            Ok((text, cut)) => {
                Loaded::Lines { lines: text.lines().map(str::to_owned).collect(), cut }
            }
            Err(failed) => failed,
        },
        Renderer::Web | Renderer::QuickLook | Renderer::External => {
            Loaded::Failed("Not drawn natively".to_owned())
        }
    }
}

fn reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "The file is not there".to_owned(),
        std::io::ErrorKind::PermissionDenied => "No permission to read the file".to_owned(),
        _ => format!("Cannot read the file: {error}"),
    }
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0)
}

fn text(path: &Path) -> Result<(String, bool), Loaded> {
    let file = std::fs::File::open(path).map_err(|error| Loaded::Failed(reason(&error)))?;
    let mut bytes = Vec::new();
    file.take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| Loaded::Failed(reason(&error)))?;
    let cut = bytes.len() as u64 > MAX_TEXT_BYTES;
    if cut {
        bytes.truncate(MAX_TEXT_BYTES as usize);
        if let Some(end) = bytes.iter().rposition(|byte| *byte == b'\n') {
            bytes.truncate(end + 1);
        }
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), cut))
}

fn too_big(bytes: u64) -> Option<Loaded> {
    (bytes > MAX_IMAGE_BYTES)
        .then(|| Loaded::Failed(format!("Too big to preview ({} MB)", bytes >> 20)))
}

fn picture(path: &Path, bytes: u64) -> Loaded {
    if let Some(failed) = too_big(bytes) {
        return failed;
    }
    let decoded = match image::open(path) {
        Ok(decoded) => decoded,
        Err(error) => return Loaded::Failed(format!("Cannot decode the picture: {error}")),
    };
    let natural = [decoded.width() as usize, decoded.height() as usize];
    let fitted = if decoded.width().max(decoded.height()) > MAX_SIDE {
        decoded.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let rgba = fitted.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Loaded::Picture { image: ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), natural }
}

/// The scale an SVG of `size` is drawn at: its longer side near `SVG_SIDE`, never more than
/// `SVG_MAX_SCALE` times its own size.
pub(crate) fn svg_scale(width: f32, height: f32) -> f32 {
    (SVG_SIDE / width.max(height).max(1.0)).min(SVG_MAX_SCALE)
}

fn svg(path: &Path, bytes: u64) -> Loaded {
    if let Some(failed) = too_big(bytes) {
        return failed;
    }
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) => return Loaded::Failed(reason(&error)),
    };
    let options = resvg::usvg::Options {
        resources_dir: path.parent().map(Path::to_path_buf),
        ..resvg::usvg::Options::default()
    };
    let tree = match resvg::usvg::Tree::from_data(&data, &options) {
        Ok(tree) => tree,
        Err(error) => return Loaded::Failed(format!("Cannot read the SVG: {error}")),
    };
    let size = tree.size();
    let scale = svg_scale(size.width(), size.height());
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(width, height) else {
        return Loaded::Failed("The SVG has no size".to_owned());
    };
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Loaded::Picture {
        image: ColorImage::from_rgba_premultiplied(
            [width as usize, height as usize],
            pixmap.data(),
        ),
        natural: [size.width().round() as usize, size.height().round() as usize],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([10, 200, 180, 255]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn a_png_decodes_at_its_own_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.png", &png(30, 20));
        let Loaded::Picture { image, natural } = load(&path, Renderer::Image) else {
            panic!("not a picture")
        };
        assert_eq!(natural, [30, 20]);
        assert_eq!(image.size, [30, 20]);
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(10, 200, 180));
    }

    #[test]
    fn a_picture_wider_than_the_texture_limit_is_fitted_and_keeps_its_natural_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "wide.png", &png(MAX_SIDE * 2, 10));
        let Loaded::Picture { image, natural } = load(&path, Renderer::Image) else {
            panic!("not a picture")
        };
        assert_eq!(natural, [MAX_SIDE as usize * 2, 10]);
        assert_eq!(image.size[0], MAX_SIDE as usize);
    }

    #[test]
    fn an_svg_is_rasterized_larger_than_its_own_size_and_paints_its_fill() {
        let dir = tempfile::tempdir().unwrap();
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="#ff0000"/></svg>"##;
        let path = write(dir.path(), "a.svg", svg);
        let Loaded::Picture { image, natural } = load(&path, Renderer::Svg) else {
            panic!("not a picture")
        };
        assert_eq!(natural, [100, 50]);
        assert_eq!(image.size, [400, 200]);
        assert_eq!(image.pixels[image.pixels.len() / 2], egui::Color32::from_rgb(255, 0, 0));
    }

    #[test]
    fn the_svg_scale_aims_at_the_target_side_and_is_capped() {
        let cases =
            [(100.0, 50.0, 4.0), (1024.0, 512.0, 2.0), (4096.0, 100.0, 0.5), (0.0, 0.0, 4.0)];
        for (width, height, want) in cases {
            assert_eq!(svg_scale(width, height), want, "{width}x{height}");
        }
    }

    #[test]
    fn text_and_diff_come_back_as_lines_and_markdown_as_its_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.rs", b"fn main() {}\n// two\n");
        assert_eq!(
            load(&path, Renderer::Text),
            Loaded::Lines { lines: vec!["fn main() {}".into(), "// two".into()], cut: false }
        );
        let md = write(dir.path(), "a.md", b"# Title\n\nBody");
        assert_eq!(load(&md, Renderer::Markdown), Loaded::Markdown("# Title\n\nBody".into()));
    }

    #[test]
    fn a_long_text_file_is_cut_at_a_line_end_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let line = "x".repeat(99) + "\n";
        let path = write(dir.path(), "big.log", line.repeat(20_000).as_bytes());
        let Loaded::Lines { lines, cut } = load(&path, Renderer::Text) else { panic!("not lines") };
        assert!(cut);
        assert!(lines.iter().all(|line| line.len() == 99), "a line was cut in the middle");
        assert_eq!(lines.len() as u64, MAX_TEXT_BYTES / 100);
    }

    #[test]
    fn a_folder_a_binary_file_a_bad_picture_and_a_missing_file_say_what_they_are() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path(), Renderer::Text), Loaded::Folder);
        let binary = write(dir.path(), "a.bin", &[0x7f, b'E', b'L', b'F', 0, 1, 2]);
        assert_eq!(load(&binary, Renderer::Text), Loaded::Binary);
        let bad = write(dir.path(), "bad.png", b"not a png");
        assert!(
            matches!(load(&bad, Renderer::Image), Loaded::Failed(text) if text.starts_with("Cannot decode"))
        );
        let gone = dir.path().join("gone.md");
        assert_eq!(load(&gone, Renderer::Markdown), Loaded::Failed("The file is not there".into()));
    }
}
