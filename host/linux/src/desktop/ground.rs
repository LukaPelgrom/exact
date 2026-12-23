//! The window's background, drawn behind its controls.
use super::*;

glib::wrapper! {
    pub(super) struct Ground(ObjectSubclass<GroundData>)
        @extends DrawingArea, Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

type Shape = (i32, i32, u16, u32);
pub(super) type Fills = std::sync::Arc<[crate::paint::Quad]>;

#[derive(Default)]
pub(super) struct GroundData {
    #[cfg(feature = "origin")]
    pub(super) opening: std::cell::OnceCell<opening::Opening>,
    pub(super) shapes: RefCell<HashMap<Shape, gdk::MemoryTexture>>,
    pub(super) node: RefCell<Option<gsk::RenderNode>>,
    pub(super) fills: RefCell<Option<(Fills, (u32, u32))>>,
    pub(super) whole: Cell<bool>,
    pub(super) drawn: Cell<bool>,
    pub(super) pending: Cell<Option<u64>>,
    pub(super) first: Cell<bool>,
    pub(super) aim: RefCell<Vec<native::aim::Request>>,
}

#[glib::object_subclass]
impl ObjectSubclass for GroundData {
    const NAME: &'static str = "ExactDesktopGround";
    type Type = Ground;
    type ParentType = DrawingArea;
}
impl ObjectImpl for GroundData {}
impl DrawingAreaImpl for GroundData {}
impl WidgetImpl for GroundData {
    fn realize(&self) {
        self.parent_realize();
        // GTK draws again by itself only when the scale rounded up changes.
        let ground = self.obj().downgrade();
        if let Some(surface) = self.obj().native().and_then(|n| n.surface()) {
            surface.connect_scale_notify(move |_| {
                ground.upgrade().iter().for_each(|g| g.queue_draw());
            });
        }
    }

    fn snapshot(&self, snapshot: &gtk4::Snapshot) {
        let ground = self.obj();
        if let Some((fills, size)) = &*self.fills.borrow() {
            if self.whole.get() != ground.whole() {
                self.node.replace(Some(ground.fills(fills, *size)));
            }
        }
        // Reuse the same node so GTK can exclude unchanged pixels from damage.
        if let Some(node) = self.node.borrow().as_ref() {
            snapshot.append_node(node);
        }
        self.drawn.set(true);
    }
}

impl Ground {
    fn color(rgba: u32, r: crate::Rect) -> gsk::RenderNode {
        gsk::ColorNode::new(&raster::rgba(rgba | 255), &Self::rect(r)).upcast()
    }

    fn rect(r: crate::Rect) -> graphene::Rect {
        graphene::Rect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
    }

    pub(super) fn whole(&self) -> bool {
        let surface = self.native().and_then(|n| n.surface());
        surface.is_none_or(|s| s.scale().fract() == 0.)
    }

    pub(super) fn fills(&self, fills: &[crate::paint::Quad], size: (u32, u32)) -> gsk::RenderNode {
        let whole = self.whole();
        self.imp().whole.set(whole);
        if !whole {
            self.imp().shapes.take();
            return Self::together(fills, size);
        }
        let full = crate::Rect::new(0, 0, size.0 as i32, size.1 as i32);
        let mut previous = self.imp().shapes.borrow_mut();
        let mut shapes = HashMap::new();
        let mut nodes = Vec::with_capacity(fills.len() + 1);
        if !fills
            .first()
            .is_some_and(|q| q.radius == 0 && q.clip == full)
        {
            nodes.push(Self::color(crate::paint::GROUND, full));
        }
        for &q in fills {
            let rect = q.rect;
            if q.radius == 0 {
                nodes.push(Self::color(q.rgba, q.clip));
                continue;
            }
            // Position and clip change independently of the rounded image.
            let key = (rect.w, rect.h, q.radius, q.rgba);
            let image = shapes
                .entry(key)
                .or_insert_with(|| previous.remove(&key).unwrap_or_else(|| Self::shape(q)));
            let node = gsk::TextureNode::new(&*image, &Self::rect(rect));
            nodes.push(if rect == q.clip {
                node.upcast()
            } else {
                gsk::ClipNode::new(&node, &Self::rect(q.clip)).upcast()
            });
        }
        *previous = shapes;
        gsk::ContainerNode::new(&nodes).upcast()
    }

    // Two fills that share an edge inside a device pixel would each cover part
    // of it and leave a seam. One bitmap has no such edge.
    pub(super) fn together(fills: &[crate::paint::Quad], size: (u32, u32)) -> gsk::RenderNode {
        let mut frame = crate::Frame::new(size.0, size.1, crate::paint::GROUND);
        fills.iter().for_each(|fill| fill.rasterize(&mut frame));
        Self::background(bytemuck::cast_slice(&frame.pixels).to_vec(), size)
    }

    fn shape(fill: crate::paint::Quad) -> gdk::MemoryTexture {
        let (width, height) = (fill.rect.w as u32, fill.rect.h as u32);
        let mut image = crate::Frame {
            width,
            height,
            pixels: vec![0; (width * height) as usize],
        };
        let rect = image.bounds();
        crate::paint::Quad {
            rect,
            clip: rect,
            ..fill
        }
        .rasterize(&mut image);
        Self::texture(
            bytemuck::cast_slice(&image.pixels).to_vec(),
            (width, height),
        )
    }

    fn texture(pixels: Vec<u8>, (w, h): (u32, u32)) -> gdk::MemoryTexture {
        // The native-endian ARGB words are opaque or transparent black.
        let format = if cfg!(target_endian = "little") {
            gdk::MemoryFormat::B8g8r8a8Premultiplied
        } else {
            gdk::MemoryFormat::A8r8g8b8Premultiplied
        };
        gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            format,
            &glib::Bytes::from_owned(pixels),
            w as usize * 4,
        )
    }

    pub(super) fn background(pixels: Vec<u8>, size: (u32, u32)) -> gsk::RenderNode {
        // Scrolling can allocate more than the painted viewport.
        let full = crate::Rect::new(0, 0, size.0 as i32, size.1 as i32);
        if let Ok(pixel) = pixels.as_slice().try_into() {
            return Self::color(u32::from_ne_bytes(pixel) << 8, full);
        }
        gsk::TextureNode::new(&Self::texture(pixels, size), &Self::rect(full)).upcast()
    }
}
