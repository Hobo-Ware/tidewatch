//! `Host`: each tab's preview, its file reads, and the one system view, which lives only while drawn.

use std::collections::HashMap;
use std::path::Path;

use egui::{Context, Id, TextureHandle, TextureOptions};

use crate::jobs::Jobs;
use crate::pictures;
use crate::preview_child::{Bounds, Child, Content};
use crate::preview_load::{Loaded, load};
use crate::preview_model::{Platform, Renderer, Source, renderer_for, title, web_address};
use crate::preview_view::{self, Body, Facts, Out};
use crate::ready_card::Seen;

const MAX_SEEN: usize = 32;

fn request_id() -> Id {
    Id::new("preview-request")
}

/// Asks the window to open `source` in the front tab's preview.
pub(crate) fn request(ctx: &Context, source: Source) {
    ctx.data_mut(|data| data.insert_temp(request_id(), Some(source)));
    ctx.request_repaint();
}

/// Local web addresses clicked anywhere this frame (a dev server's link in the chat) open in the
/// preview; the browser keeps every other address.
pub(crate) fn claim_local_links(ctx: &Context) {
    let mut claimed = None;
    ctx.output_mut(|out| {
        out.commands.retain(|command| {
            let egui::OutputCommand::OpenUrl(open) = command else { return true };
            let local = crate::preview_model::from_link(&open.url, None)
                .filter(|source| matches!(source, Source::Url(_)));
            let Some(source) = local else { return true };
            claimed = Some(source);
            false
        });
    });
    if let Some(source) = claimed {
        request(ctx, source);
    }
}

pub(crate) fn take_request(ctx: &Context) -> Option<Source> {
    ctx.data_mut(|data| data.remove_temp::<Option<Source>>(request_id())).flatten()
}

enum State {
    Loading,
    Picture(TextureHandle, [usize; 2]),
    Ready(Loaded),
    Child(Option<String>),
}

struct Open {
    source: Source,
    renderer: Renderer,
    generation: u64,
    state: State,
}

struct Done {
    tab: u64,
    generation: u64,
    loaded: Loaded,
}

struct Drawn {
    generation: u64,
    tab: u64,
    content: Content,
    bounds: Bounds,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DevHide {
    after_s: f64,
    opened_at: Option<f64>,
}

pub(crate) struct Host {
    open: HashMap<u64, Open>,
    /// Every preview shown in a tab, oldest first, so a closed one can be opened again.
    seen: HashMap<u64, Vec<Seen<Source>>>,
    jobs: Jobs<Done>,
    generation: u64,
    drawn: Option<Drawn>,
    child: Option<Child>,
    dev_open: Option<Source>,
    dev_hide: Option<DevHide>,
    dev_snapshot: Option<(std::path::PathBuf, Option<f64>)>,
    platform: Platform,
}

impl Host {
    pub(crate) fn from_env() -> Self {
        let home = tidewatch_core::paths::home_dir();
        let dev_open = std::env::var("TIDEWATCH_DEV_PREVIEW")
            .ok()
            .and_then(|value| dev_source(&value, home.as_deref()));
        let dev_hide = std::env::var("TIDEWATCH_DEV_PREVIEW_HIDE")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .map(|after_s| DevHide { after_s, opened_at: None });
        Self {
            open: HashMap::new(),
            seen: HashMap::new(),
            jobs: Jobs::new(),
            generation: 0,
            drawn: None,
            child: None,
            dev_open,
            dev_hide,
            dev_snapshot: std::env::var_os("TIDEWATCH_DEV_PREVIEW_SNAPSHOT")
                .map(|path| (path.into(), None)),
            platform: Platform::current(),
        }
    }

    pub(crate) fn take_dev_open(&mut self) -> Option<Source> {
        self.dev_open.take()
    }

    /// Whether the dev hide is due at `now` (once).
    pub(crate) fn dev_hide_due(&mut self, tab: u64, now: f64) -> bool {
        let Some(hide) = &mut self.dev_hide else { return false };
        if !self.open.contains_key(&tab) {
            return false;
        }
        let opened_at = *hide.opened_at.get_or_insert(now);
        if now - opened_at < hide.after_s {
            return false;
        }
        self.dev_hide = None;
        true
    }

    pub(crate) fn showing(&self, tab: u64) -> bool {
        self.open.contains_key(&tab)
    }

    /// Opens `source` in `tab`'s preview. A source no renderer in the window can draw goes to the
    /// system's own app instead, and the preview stays as it was.
    pub(crate) fn open(&mut self, tab: u64, source: Source, ctx: &Context) {
        let renderer = renderer_for(&source, self.platform);
        if renderer == Renderer::External {
            open_outside(&source);
            return;
        }
        let seen = self.seen.entry(tab).or_default();
        seen.push(Seen { what: source.clone(), at_ms: tidewatch_core::clock::now_ms() });
        seen.drain(..seen.len().saturating_sub(MAX_SEEN));
        self.generation += 1;
        let generation = self.generation;
        let state = match (&source, renderer.is_native_child()) {
            (Source::File(path), false) => {
                let path = path.clone();
                self.jobs.spawn(ctx, move || Done {
                    tab,
                    generation,
                    loaded: load(&path, renderer),
                });
                State::Loading
            }
            _ => State::Child(None),
        };
        self.open.insert(tab, Open { source, renderer, generation, state });
        ctx.request_repaint();
    }

    pub(crate) fn seen(&self, tab: u64) -> &[Seen<Source>] {
        self.seen.get(&tab).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn close(&mut self, tab: u64) {
        self.open.remove(&tab);
    }

    /// Forgets the previews of tabs that are gone.
    pub(crate) fn retain_tabs(&mut self, alive: impl Fn(u64) -> bool) {
        self.open.retain(|tab, _| alive(*tab));
        self.seen.retain(|tab, _| alive(*tab));
    }

    /// Takes finished reads; a picture becomes its texture here, once.
    pub(crate) fn drain(&mut self, ctx: &Context) {
        for done in self.jobs.drain() {
            let Some(open) =
                self.open.get_mut(&done.tab).filter(|o| o.generation == done.generation)
            else {
                continue;
            };
            open.state = match done.loaded {
                Loaded::Picture { image, natural } => {
                    let name = format!("preview-{}", done.generation);
                    State::Picture(ctx.load_texture(name, image, TextureOptions::LINEAR), natural)
                }
                other => State::Ready(other),
            };
        }
    }

    /// Draws `tab`'s preview in `area`. Returns false when it has none.
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        tab: u64,
        keys_free: bool,
    ) -> bool {
        let Some(open) = self.open.get(&tab) else { return false };
        let home = tidewatch_core::paths::home_dir();
        let (dir, name) = title(&open.source, home.as_deref());
        let body = match &open.state {
            State::Loading => Body::Loading,
            State::Picture(texture, natural) => Body::Picture(texture, *natural),
            State::Ready(loaded) => Body::Ready(loaded),
            State::Child(error) => Body::Child(error.as_deref()),
        };
        let facts = Facts {
            id: Id::new(("preview", tab, open.generation)),
            title: (&dir, &name),
            renderer: open.renderer,
            is_file: matches!(open.source, Source::File(_)),
            body,
            keys_free,
        };
        let shown = preview_view::show(ui, area, &facts);
        if let Some(rect) = shown.child {
            self.drawn = Some(Drawn {
                generation: open.generation,
                tab,
                content: content_of(&open.source, open.renderer),
                bounds: Bounds::of(rect, ui.ctx().zoom_factor()),
            });
        }
        let source = open.source.clone();
        match shown.out {
            Some(Out::Back) => {
                self.close(tab);
                ui.ctx().request_repaint();
            }
            Some(Out::Open) => open_outside(&source),
            Some(Out::Reveal) => {
                if let Source::File(path) = &source {
                    pictures::reveal(path);
                }
            }
            Some(Out::Reload) => {
                if let Some(child) = &self.child {
                    child.reload();
                }
            }
            None => {}
        }
        true
    }

    /// Puts the system view where the preview drew its body this frame, creates it when another
    /// preview was opened, and drops it when the preview was not drawn. `covered`: a dialog or menu is over it.
    pub(crate) fn end_frame(&mut self, window: &eframe::Frame, covered: bool, now: f64) {
        let Some(drawn) = self.drawn.take() else {
            self.child = None;
            return;
        };
        if self.child.as_ref().is_some_and(|child| child.generation != drawn.generation) {
            self.child = None;
        }
        if self.child.is_none() {
            match Child::create(window, drawn.generation, &drawn.content, drawn.bounds) {
                Ok(child) => self.child = Some(child),
                Err(error) => {
                    if let Some(open) = self.open.get_mut(&drawn.tab) {
                        open.state = State::Child(Some(error));
                    }
                    return;
                }
            }
        }
        if let Some(child) = &mut self.child {
            child.place(drawn.bounds);
            child.set_visible(!covered);
            self.dev_snapshot = dev_snapshot(self.dev_snapshot.take(), child, now);
        }
    }

    /// The window is out of sight this frame: the system view goes as if the preview was not drawn.
    pub(crate) fn dev_snapshot_pending(&self) -> bool {
        self.dev_snapshot.is_some() && self.child.is_some()
    }

    pub(crate) fn drop_drawn(&mut self) {
        self.drawn = None;
    }
}

const DEV_SNAPSHOT_AFTER_S: f64 = 4.0;

fn dev_snapshot(
    wanted: Option<(std::path::PathBuf, Option<f64>)>,
    child: &Child,
    now: f64,
) -> Option<(std::path::PathBuf, Option<f64>)> {
    let (path, since) = wanted?;
    let since = since.unwrap_or(now);
    if now - since < DEV_SNAPSHOT_AFTER_S {
        return Some((path, Some(since)));
    }
    child.snapshot(path);
    None
}

fn content_of(source: &Source, renderer: Renderer) -> Content {
    match (source, renderer) {
        (Source::File(path), Renderer::QuickLook) => Content::Document(path.clone()),
        _ => Content::Page(web_address(source)),
    }
}

fn dev_source(value: &str, home: Option<&Path>) -> Option<Source> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    crate::preview_model::from_link(value, home).or_else(|| {
        let is_web = value.starts_with("http://") || value.starts_with("https://");
        Some(if is_web { Source::Url(value.to_owned()) } else { Source::File(value.into()) })
    })
}

/// Through the system opener, not `Context::open_url`, which the window claims for the preview.
fn open_outside(source: &Source) {
    match source {
        Source::Url(url) => pictures::open_picture(Path::new(url)),
        Source::File(path) => pictures::open_picture(path),
    }
}

#[cfg(test)]
mod tests;
