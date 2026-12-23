//! The pictures, symbols and vectors packed with an app (LLP 1271.003).
use crate::web_pictures::Web;
use display::host::artwork::{Art, Artist, Subject};
use display::{Picture, Pictures};
use exact_core_plan::vocab::{NodeType, PropId};
use exact_plan::{BindingKind, Plan};
use exact_vector::record::{decode_runtime, Dynamic, Record};
use exact_windows_raster::Inks;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// The most pixels one drawing holds. A larger box stretches a drawing of this size.
const DRAWN: u64 = 16 << 20;
/// Drawings kept between frames, in pixels.
const KEPT: usize = 4 << 20;

/// What a package holds beside its plan.
#[derive(Clone, Debug, Default)]
pub struct Artwork {
    /// Encoded files by the source an image names.
    pub pictures: BTreeMap<String, Vec<u8>>,
    symbols: BTreeMap<String, Record>,
    vectors: BTreeMap<u32, Record>,
}

impl Artwork {
    /// Symbols go by their name after `symbol:`, and vectors by their place in the plan.
    pub fn read(
        pictures: BTreeMap<String, Vec<u8>>,
        symbols: &BTreeMap<String, Vec<u8>>,
        vectors: &BTreeMap<u32, Vec<u8>>,
    ) -> Result<Self, String> {
        fn records<K: Clone + Ord>(
            all: &BTreeMap<K, Vec<u8>>,
        ) -> Result<BTreeMap<K, Record>, String> {
            all.iter()
                .map(|(key, bytes)| Ok((key.clone(), decode_runtime(bytes)?)))
                .collect()
        }
        Ok(Self {
            pictures,
            symbols: records(symbols)?,
            vectors: records(vectors)?,
        })
    }

    /// Whether a plan shows a picture or a drawing.
    pub fn needed(plan: &Plan) -> bool {
        let shows = [NodeType::Image as u8, NodeType::Svg as u8];
        plan.nodes.iter().any(|n| shows.contains(&n.node_type))
    }

    /// Every literal source and drawing of `plan` is here.
    pub(crate) fn covers(&self, plan: &Plan) -> Result<(), String> {
        for source in sources(plan).into_iter().flatten().flatten() {
            let held = match source.strip_prefix("symbol:") {
                Some(name) => self.symbols.contains_key(name),
                None => {
                    source.is_empty()
                        || self.pictures.contains_key(&source)
                        || exact_linux_api::read_url(&source)
                }
            };
            if !held {
                return Err(format!("The app's package has no picture `{source}`."));
            }
        }
        let drawn = |node: &exact_plan::NodesRow| node.node_type == NodeType::Svg as u8;
        for (site, _) in plan.nodes.iter().enumerate().filter(|(_, n)| drawn(n)) {
            if !self.vectors.contains_key(&(site as u32)) {
                return Err("The app's package has no drawing for an `svg`.".into());
            }
        }
        Ok(())
    }
}

/// Each image's literal sources, or `None` for a source that data supplies.
fn sources(plan: &Plan) -> Vec<Option<BTreeSet<String>>> {
    let mut found = Vec::new();
    for node in plan.nodes.iter() {
        for b in node.bindings.iter().map(|id| plan.binding(id)) {
            if b.kind == BindingKind::Prop && b.id == PropId::ImageSource as u16 {
                found.push(exact_linux_api::image_sources(plan, &node, &b));
            }
        }
    }
    found
}

/// Whether an image can name a picture outside the package.
pub(crate) fn remote(plan: &Plan) -> bool {
    let web = |names: BTreeSet<String>| names.iter().any(|s| exact_linux_api::read_url(s));
    sources(plan).into_iter().any(|names| names.is_none_or(web))
}

/// The package's own pictures, each decoded when an image first shows it.
type Sizes = Arc<Mutex<HashMap<String, Option<(f32, f32)>>>>;

/// Give each image its picture from the package or the network.
pub(crate) fn pictures(
    artwork: Arc<Artwork>,
    mut web: Option<(Pictures, Web)>,
) -> (Pictures, Box<dyn Artist>) {
    let sizes = Sizes::default();
    let painter = Painter {
        artwork: artwork.clone(),
        local: sizes.clone(),
        web: web.as_ref().map(|(_, web)| web.clone()),
        drawings: HashMap::new(),
        kept: 0,
    };
    let provide = move |source: &str| {
        if source.starts_with("symbol:") {
            return None;
        }
        if let Some(bytes) = artwork.pictures.get(source) {
            let failed = sizes.lock().unwrap().get(source) == Some(&None);
            let raster = (!failed)
                .then(|| exact_linux_api::raster(bytes).ok())
                .flatten();
            let size = raster.as_ref().map(|r| (r.width as f32, r.height as f32));
            sizes.lock().unwrap().insert(source.to_owned(), size);
            return crate::picture::fit(raster?, 1024).ok();
        }
        web.as_mut().and_then(|(ask, _)| ask(source))
    };
    (Box::new(provide), Box::new(painter))
}

#[derive(Eq, Hash, PartialEq)]
enum Name {
    Symbol(String),
    Vector(u32),
}

struct Painter {
    artwork: Arc<Artwork>,
    local: Sizes,
    web: Option<Web>,
    drawings: HashMap<(Name, Inks, (u32, u32)), Rc<Picture>>,
    kept: usize,
}

impl Artist for Painter {
    fn draw(&mut self, art: &Art<'_>) -> Option<Rc<Picture>> {
        let (name, record) = match art.subject {
            Subject::Symbol(name) => (
                Name::Symbol(name.to_owned()),
                self.artwork.symbols.get(name)?,
            ),
            Subject::Vector { site, .. } => (Name::Vector(site), self.artwork.vectors.get(&site)?),
        };
        let bound = |row: &exact_vector::record::Row| {
            let Subject::Vector { parts, .. } = art.subject else {
                return None;
            };
            let part = parts.iter().find(|part| part.site == row.site)?;
            Some(match row.what {
                Dynamic::Fill => part.fill,
                Dynamic::Stroke => part.stroke,
                _ => part.current,
            })
        };
        let inks = Inks {
            current: art.ink,
            // A part inside a branch that is not shown has no colour.
            bound: record
                .rows
                .iter()
                .map(|row| bound(row).unwrap_or(0))
                .collect(),
            dark: art.dark,
        };
        let size = bounded(art.size);
        let key = (name, inks, size);
        if let Some(picture) = self.drawings.get(&key) {
            return Some(picture.clone());
        }
        let pixels = exact_windows_raster::draw(record, &key.1, size)?;
        if self.kept + pixels.len() > KEPT {
            self.drawings.clear();
            self.kept = 0;
        }
        self.kept += pixels.len();
        let picture = Rc::new(Picture {
            width: size.0,
            height: size.1,
            pixels,
        });
        self.drawings.insert(key, picture.clone());
        Some(picture)
    }

    fn outcome(&mut self, source: &str) -> Option<Result<(f32, f32), ()>> {
        if self.artwork.pictures.contains_key(source) {
            let size = *self.local.lock().unwrap().get(source)?;
            return Some(size.ok_or(()));
        }
        self.web.as_ref()?.outcome(source)
    }
}

/// Reduce a very large box, keeping its shape.
fn bounded((w, h): (u32, u32)) -> (u32, u32) {
    let area = u64::from(w) * u64::from(h);
    let scale = (DRAWN as f64 / area as f64).sqrt();
    let side = |n: u32| match scale < 1.0 {
        true => ((f64::from(n) * scale) as u32).clamp(1, exact_windows_raster::LARGEST),
        false => n.min(exact_windows_raster::LARGEST),
    };
    (side(w), side(h))
}
