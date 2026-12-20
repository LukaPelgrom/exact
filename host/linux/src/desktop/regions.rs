//! Native children of a compiled region. The worker transfers data, never GTK objects.
use super::{Control, Native, Widget};
use exact_core_plan::remote::{Content, Site};
use gtk4::prelude::*;
use std::sync::Arc;

use futures_channel::oneshot;

pub fn present<H: crate::Http + Send + 'static>(
    app: exact_linux_api::App,
    plan: exact_plan::Plan,
    entry: super::LaunchUrl,
    provider: H,
    failure: oneshot::Receiver<()>,
) -> Result<(), String> {
    let catalogue = super::vector::decode(&app)?;
    let options = super::Options {
        entry,
        dev: app.dev,
        sample_failure: Some(failure),
        ..Default::default()
    };
    let start = super::worker::work::<false, _, H>(plan, false, catalogue, move |_| {
        Ok((app.images, (), provider))
    });
    super::window(app.name, options, start)
}

pub(super) fn warn(root: &gtk4::Overlay, signal: oneshot::Receiver<()>) {
    let banner = gtk4::Label::builder()
        .label("Private sample unavailable or busy. Reopen the app to retry.")
        .wrap(true)
        .valign(gtk4::Align::End)
        .accessible_role(gtk4::AccessibleRole::Alert)
        .visible(false)
        .build();
    banner.add_css_class("background");
    banner.add_css_class("error");
    root.add_overlay(&banner);
    gtk4::glib::MainContext::default().spawn_local(async move {
        if signal.await.is_ok() {
            banner.set_visible(true)
        }
    });
}

pub trait Registry {
    fn sites(&self) -> &[Site];
    fn projection(&self, site: usize, content: Content<'_>) -> Projection;
}

pub struct Projection {
    pub create: Box<dyn Fn() -> Box<dyn Pane> + Send>,
    pub frame: Option<(u64, Arc<[u8]>)>,
}

pub trait Pane {
    fn widget(&self) -> Widget;
    /// Return false on refusal and leave the last good presentation intact.
    fn present(&mut self, revision: u64, data: &[u8]) -> bool;
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    site: usize,
    row: Option<String>,
}

pub(super) struct Packet {
    key: Key,
    projection: Projection,
}

pub(super) fn resolve(
    registry: &dyn Registry,
    engine: &exact_core_engine::CoreEngine,
    node: u32,
) -> Option<Box<Packet>> {
    let (site, content) = engine.terminal_region(node, registry.sites())?;
    let row = match content {
        Content::Widget { row } => row.map(str::to_owned),
        Content::Screen { .. } => None,
    };
    Some(Box::new(Packet {
        key: Key { site, row },
        projection: registry.projection(site, content),
    }))
}

pub(super) struct Mount {
    key: Key,
    pane: Box<dyn Pane>,
    latest: u64,
    visible: bool,
}

impl Mount {
    fn new(packet: &Packet) -> Self {
        Self {
            key: packet.key.clone(),
            pane: (packet.projection.create)(),
            latest: 0,
            visible: false,
        }
    }

    fn update(&mut self, projection: &Projection) -> bool {
        if let Some((revision, data)) = &projection.frame {
            if *revision > self.latest {
                self.latest = *revision;
                self.visible |= self.pane.present(*revision, data);
            }
        }
        self.visible
    }
}

impl Native {
    pub(super) fn same_region(&self, c: &Control) -> bool {
        self.region.as_ref().map(|m| &m.key) == c.region.as_ref().map(|p| &p.key)
    }

    pub(super) fn mount(&mut self, c: &Control) -> bool {
        let Some(packet) = &c.region else {
            return false;
        };
        let parent = self.container().clone();
        let mount = self
            .region
            .get_or_insert_with(|| Box::new(Mount::new(packet)));
        if !mount.update(&packet.projection) {
            return false;
        }
        let widget = mount.pane.widget();
        widget.set_size_request(c.rect.w, c.rect.h);
        if widget.parent().is_none() {
            parent.put(&widget, 0., 0.);
        }
        true
    }
}

#[cfg(test)]
#[path = "regions_tests.rs"]
mod tests;
