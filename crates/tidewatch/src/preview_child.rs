//! The system views laid over the preview's body on macOS: a wry web view and a Quick Look view.
//! Dropping a `Child` removes its view, and the web page with it.

use std::path::PathBuf;

/// Where the child sits, in the window's logical points (egui points times the zoom factor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Bounds {
    pub(crate) fn of(rect: egui::Rect, zoom: f32) -> Self {
        let zoom = f64::from(zoom);
        Self {
            x: (f64::from(rect.left()) * zoom).round(),
            y: (f64::from(rect.top()) * zoom).round(),
            width: (f64::from(rect.width()) * zoom).round().max(1.0),
            height: (f64::from(rect.height()) * zoom).round().max(1.0),
        }
    }
}

/// What a child shows: the web address, or the file Quick Look reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    Page(String),
    Document(PathBuf),
}

pub(crate) struct Child {
    /// Which opening of a preview it shows: the same file opened again is a new view, so it is read
    /// again.
    pub(crate) generation: u64,
    bounds: Bounds,
    visible: bool,
    view: imp::View,
}

impl Child {
    pub(crate) fn create(
        window: &eframe::Frame,
        generation: u64,
        content: &Content,
        bounds: Bounds,
    ) -> Result<Self, String> {
        let view = match content {
            Content::Page(address) => imp::page(window, address, bounds)?,
            Content::Document(path) => imp::document(window, path, bounds)?,
        };
        Ok(Self { generation, bounds, visible: true, view })
    }

    pub(crate) fn place(&mut self, bounds: Bounds) {
        if bounds != self.bounds {
            self.bounds = bounds;
            imp::place(&self.view, bounds);
        }
    }

    /// Hides it under a dialog or a menu egui draws over the body, which a system view would cover.
    pub(crate) fn set_visible(&mut self, visible: bool) {
        if visible != self.visible {
            self.visible = visible;
            imp::set_visible(&self.view, visible);
        }
    }

    pub(crate) fn reload(&self) {
        imp::reload(&self.view);
    }

    /// Dev only: the page as a TIFF at `path`, written off the UI thread; screen captures do not
    /// see the window from an agent run.
    pub(crate) fn snapshot(&self, path: PathBuf) {
        eprintln!("tidewatch: preview web view at {:?}", self.bounds);
        imp::snapshot(&self.view, path);
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        imp::remove(&self.view);
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly as _};
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
    use objc2_quick_look_ui::{QLPreviewView, QLPreviewViewStyle};
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::Bounds;

    pub(super) enum View {
        Page(wry::WebView),
        Document { look: Retained<QLPreviewView>, parent: Retained<NSView> },
    }

    fn rect(bounds: Bounds) -> wry::Rect {
        wry::Rect {
            position: LogicalPosition::new(bounds.x, bounds.y).into(),
            size: LogicalSize::new(bounds.width, bounds.height).into(),
        }
    }

    pub(super) fn page(
        window: &eframe::Frame,
        address: &str,
        bounds: Bounds,
    ) -> Result<View, String> {
        wry::WebViewBuilder::new()
            .with_url(address)
            .with_bounds(rect(bounds))
            .with_focused(false)
            .with_background_color((255, 255, 255, 255))
            .with_accept_first_mouse(true)
            .build_as_child(window)
            .map(View::Page)
            .map_err(|error| format!("The web view did not start: {error}"))
    }

    /// The window's content view. The handle borrows eframe's live winit view for this frame;
    /// retaining it keeps the view alive for as long as it is used here.
    #[allow(unsafe_code)]
    fn content_view(window: &eframe::Frame) -> Option<Retained<NSView>> {
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return None };
        unsafe { Retained::retain(appkit.ns_view.as_ptr().cast::<NSView>()) }
    }

    /// AppKit counts from the bottom of an unflipped view.
    fn frame_in(parent: &NSView, bounds: Bounds) -> NSRect {
        let y = if parent.isFlipped() {
            bounds.y
        } else {
            parent.frame().size.height - bounds.y - bounds.height
        };
        NSRect::new(NSPoint::new(bounds.x, y), NSSize::new(bounds.width, bounds.height))
    }

    /// The Quick Look calls are `unsafe fn` only because every generated binding is: they run on
    /// the main thread (the marker proves it) with a live view and an owned URL.
    #[allow(unsafe_code)]
    pub(super) fn document(
        window: &eframe::Frame,
        path: &Path,
        bounds: Bounds,
    ) -> Result<View, String> {
        let mtm = MainThreadMarker::new().ok_or("Quick Look needs the main thread")?;
        let parent = content_view(window).ok_or("No window to show Quick Look in")?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let view = unsafe {
            QLPreviewView::initWithFrame_style(
                QLPreviewView::alloc(mtm),
                frame_in(&parent, bounds),
                QLPreviewViewStyle::Normal,
            )
        }
        .ok_or("Quick Look did not start")?;
        unsafe {
            view.setShouldCloseWithWindow(false);
            view.setPreviewItem(Some(objc2::runtime::ProtocolObject::from_ref(&*url)));
        }
        parent.addSubview(&view);
        Ok(View::Document { look: view, parent })
    }

    pub(super) fn place(view: &View, bounds: Bounds) {
        match view {
            View::Page(page) => {
                if let Err(error) = page.set_bounds(rect(bounds)) {
                    eprintln!("tidewatch: cannot move the web view: {error}");
                }
            }
            View::Document { look, parent } => look.setFrame(frame_in(parent, bounds)),
        }
    }

    pub(super) fn set_visible(view: &View, visible: bool) {
        match view {
            View::Page(page) => {
                let _ = page.set_visible(visible);
            }
            View::Document { look, .. } => look.setHidden(!visible),
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn reload(view: &View) {
        match view {
            View::Page(page) => {
                let _ = page.reload();
            }
            View::Document { look, .. } => unsafe { look.refreshPreviewItem() },
        }
    }

    /// WebKit calls the block on the main thread once the page is drawn; the bytes are written on a
    /// thread of their own.
    #[allow(unsafe_code)]
    pub(super) fn snapshot(view: &View, path: std::path::PathBuf) {
        use objc2_web_kit::WKWebView;
        use wry::WebViewExtMacOS as _;
        let View::Page(page) = view else { return };
        let web = page.webview();
        let handler = block2::RcBlock::new(
            move |image: *mut objc2_app_kit::NSImage, _: *mut objc2_foundation::NSError| {
                let Some(image) = (unsafe { image.as_ref() }) else { return };
                let Some(bytes) = image.TIFFRepresentation().map(|data| data.to_vec()) else {
                    return;
                };
                let path = path.clone();
                std::thread::spawn(move || {
                    if let Err(error) = std::fs::write(&path, bytes) {
                        eprintln!("tidewatch: cannot save the page snapshot: {error}");
                    }
                });
            },
        );
        let web: &WKWebView = &web;
        unsafe { web.takeSnapshotWithConfiguration_completionHandler(None, &handler) };
    }

    /// See `document` for why the Quick Look call is `unsafe`.
    #[allow(unsafe_code)]
    pub(super) fn remove(view: &View) {
        match view {
            View::Page(_) => {}
            View::Document { look, .. } => {
                unsafe { look.close() };
                look.removeFromSuperview();
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::path::Path;

    use super::Bounds;

    pub(super) enum View {}

    const NOT_BUILT: &str = "Previews of pages and documents are built for macOS only";

    pub(super) fn page(_: &eframe::Frame, _: &str, _: Bounds) -> Result<View, String> {
        Err(NOT_BUILT.to_owned())
    }

    pub(super) fn document(_: &eframe::Frame, _: &Path, _: Bounds) -> Result<View, String> {
        Err(NOT_BUILT.to_owned())
    }

    pub(super) fn place(view: &View, _: Bounds) {
        match *view {}
    }

    pub(super) fn set_visible(view: &View, _: bool) {
        match *view {}
    }

    pub(super) fn reload(view: &View) {
        match *view {}
    }

    pub(super) fn remove(view: &View) {
        match *view {}
    }

    pub(super) fn snapshot(view: &View, _: std::path::PathBuf) {
        match *view {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_egui_points_times_the_zoom_and_never_empty() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.2, 20.6), egui::vec2(300.0, 0.0));
        assert_eq!(Bounds::of(rect, 1.0), Bounds { x: 10.0, y: 21.0, width: 300.0, height: 1.0 });
        assert_eq!(Bounds::of(rect, 1.25), Bounds { x: 13.0, y: 26.0, width: 375.0, height: 1.0 });
    }
}
