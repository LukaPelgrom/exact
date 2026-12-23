//! Pictures' sizes and results, and drawings, for a window that paints itself (LLP 1271.003).
use super::*;
use exact_core_engine::{ImageNodeRow, VectorNodeRow};
use exact_image_api::ImageSize;
use std::cell::RefCell;
use std::rc::Rc;

/// What a drawing shows.
#[derive(Clone, Copy, Debug)]
pub enum Subject<'a> {
    /// An image's `symbol:` source.
    Symbol(&'a str),
    /// The `svg` at this place in the plan, with the colours its parts have now.
    Vector { site: u32, parts: &'a [Part] },
}

/// The colours of one part of a drawing, each `0xRRGGBBAA`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Part {
    pub site: u32,
    pub current: u32,
    pub fill: u32,
    pub stroke: u32,
}

pub struct Art<'a> {
    pub subject: Subject<'a>,
    /// `currentColor` at the drawing.
    pub ink: u32,
    pub dark: bool,
    /// The box to fill, in the frame's pixels.
    pub size: (u32, u32),
}

/// Draws symbols and vectors, and knows what became of each picture.
pub trait Artist {
    fn draw(&mut self, art: &Art<'_>) -> Option<Rc<Picture>>;

    /// A source's natural size, or its failure. `None` while it loads.
    fn outcome(&mut self, source: &str) -> Option<Result<(f32, f32), ()>>;
}

type Size = (f32, f32);

/// How a symbol image looks now.
pub(crate) struct Symbol {
    /// Its natural side, which `font` sets.
    pub side: f32,
    pub tint: Option<[u32; 2]>,
    pub role: Option<u8>,
    /// A native button measures and draws its symbol with its caption.
    caption: bool,
}

pub struct Artwork {
    pub(crate) artist: RefCell<Box<dyn Artist>>,
    /// The rows last read, and the engine's turn then.
    images: Vec<ImageNodeRow>,
    rows: Vec<VectorNodeRow>,
    turn: u64,
    pub(crate) symbols: HashMap<u32, Symbol>,
    /// The colour rows of each `svg` and its parts. The first is the `svg` itself.
    pub(crate) vectors: HashMap<u32, Vec<VectorNodeRow>>,
    /// What the engine has been told of each image and generation.
    told: HashMap<(u32, u32), (String, Option<Size>)>,
}

impl Artwork {
    fn new(artist: Box<dyn Artist>) -> Self {
        Self {
            artist: RefCell::new(artist),
            images: Vec::new(),
            rows: Vec::new(),
            turn: 0,
            symbols: HashMap::new(),
            vectors: HashMap::new(),
            told: HashMap::new(),
        }
    }

    fn follow(
        &mut self,
        scene: &Snapshot,
        images: Vec<ImageNodeRow>,
        rows: Vec<VectorNodeRow>,
        side: impl Fn(u32) -> f32,
    ) {
        let button = |id: &u32| {
            scene
                .item(*id)
                .is_some_and(|i| Kind::of(i.node.kind) == Some(Kind::Button))
        };
        let symbol = |row: &ImageNodeRow| Symbol {
            side: side(row.node),
            tint: row.tint,
            role: row.tint_role,
            caption: std::iter::successors(scene.parent(row.node), |&id| scene.parent(id))
                .any(|id| button(&id)),
        };
        self.symbols = images
            .iter()
            .filter(|row| row.kind == 2)
            .map(|row| (row.node, symbol(row)))
            .collect();
        self.images = images;
        self.vectors.clear();
        for row in &rows {
            let root = std::iter::successors(Some(row.node), |&id| scene.parent(id)).find(|&id| {
                scene
                    .item(id)
                    .is_some_and(|i| Kind::of(i.node.kind) == Some(Kind::Svg))
            });
            if let Some(root) = root {
                self.vectors.entry(root).or_default().push(row.clone());
            }
        }
        for (&root, rows) in &mut self.vectors {
            rows.sort_by_key(|row| row.node != root);
        }
        self.rows = rows;
        let live = |&(node, generation): &(u32, u32), _: &mut _| {
            scene
                .item(node)
                .is_some_and(|i| i.node.generation == generation)
        };
        self.told.retain(live);
    }
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// Draw this app's symbols and vectors with `artist`, and tell its images what loaded.
    pub fn artwork_with(&mut self, artist: Box<dyn Artist>) -> Result<(), String> {
        self.artwork = Some(Box::new(Artwork::new(artist)));
        self.follow_artwork()?;
        self.stale = true;
        self.settle()
    }

    /// Read the applied revision's images and drawings.
    pub(super) fn follow_artwork(&mut self) -> Result<(), String> {
        if let Some(artwork) = self.artwork.as_deref_mut() {
            artwork.turn = self.engine.next_turn_index();
            let (images, rows) = self.engine.image_and_vector_rows()?;
            let side = |node| self.engine.font_size(node).unwrap_or(16.);
            artwork.follow(&self.snapshot, images, rows, side);
        }
        Ok(())
    }

    /// A change of a drawing's paint or a symbol's size alone publishes no
    /// revision of the scene. Read them again after a turn that published none.
    pub(super) fn repaint_artwork(&mut self) -> Result<(), String> {
        let turn = self.engine.next_turn_index();
        let Some(artwork) = self.artwork.as_deref_mut() else {
            return Ok(());
        };
        let empty = artwork.rows.is_empty() && artwork.symbols.is_empty();
        if std::mem::replace(&mut artwork.turn, turn) == turn || empty {
            return Ok(());
        }
        let (images, rows) = self.engine.image_and_vector_rows()?;
        let sized = |(&id, symbol): (&u32, &Symbol)| {
            self.engine
                .font_size(id)
                .is_none_or(|side| side == symbol.side)
        };
        if images != artwork.images || rows != artwork.rows || !artwork.symbols.iter().all(sized) {
            self.follow_artwork()?;
            self.stale = true;
        }
        Ok(())
    }

    /// Give the engine each natural size it does not have, and each image's `load` or
    /// `error` once for a source. Returns whether the engine has something to run.
    pub(super) fn report_artwork(&mut self) -> Result<bool, String> {
        // A size or a result names the revision on screen.
        if self.unshown.is_some() || self.awaiting_display {
            return Ok(false);
        }
        let Some(artwork) = self.artwork.as_deref_mut() else {
            return Ok(false);
        };
        let header = self.snapshot.header;
        let mut sizes = Vec::new();
        let mut results = Vec::new();
        for row in &artwork.images {
            let Some(item) = self.snapshot.item(row.node) else {
                continue;
            };
            let generation = item.node.generation;
            let outcome = match artwork.symbols.get(&row.node) {
                Some(symbol) if symbol.caption => None,
                Some(symbol) => Some(Ok((symbol.side, symbol.side))),
                None => artwork.artist.get_mut().outcome(&row.source),
            };
            let Some(outcome) = outcome else {
                continue;
            };
            let size = outcome.ok();
            let told = artwork.told.get(&(row.node, generation));
            let same = told.is_some_and(|(source, _)| *source == row.source);
            if same && told.is_some_and(|(_, told)| *told == size) {
                continue;
            }
            if let Some((width, height)) = size {
                sizes.push(ImageSize {
                    node: row.node,
                    generation,
                    session: header.session,
                    revision: header.revision,
                    source: row.source.clone(),
                    width,
                    height,
                });
            }
            results.push((row.clone(), generation, size, same));
        }
        if results.is_empty() {
            return Ok(false);
        }
        match self.engine.image_sizes(&sizes) {
            Verdict::Accepted | Verdict::Idle => (),
            // The scene moved on. The next frame asks again.
            Verdict::Dropped => return Ok(false),
            verdict => return Err(format!("could not measure images: {verdict:?}")),
        }
        for (row, generation, size, same) in results {
            if !same {
                self.engine
                    .terminal_image_result(&row, generation, size.is_some())?;
            }
            let artwork = self.artwork.as_deref_mut().unwrap();
            artwork
                .told
                .insert((row.node, generation), (row.source, size));
        }
        Ok(true)
    }
}
