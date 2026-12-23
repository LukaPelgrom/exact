//! Check literal media sources in the app's bundled folders. For UIKit,
//! also collect complete SVG paths an image can select (LLP 1240.003 D4).

use crate::LowerError;
use contract_syntax::{Component, Expr, File, Node, Span};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The folders the build bundles into the app.
const BUNDLED: &[&str] = &["assets", "deck"];

/// Literal bundled paths, and SVG image files checked by the native parser
/// (LLP 1011.001 D5), once per place written.
pub(crate) fn check(
    view: &[Node],
    root: &Path,
    native: bool,
    mut reads: Option<&mut crate::LowerReads>,
) -> (Vec<LowerError>, Vec<LowerError>) {
    let (mut out, mut warnings) = (Vec::new(), Vec::new());
    let mut images = HashMap::new();
    let mut seen = HashSet::new();
    sources(view, |what, source, span| {
        // Inlined components can repeat a literal at the same source location.
        if !seen.insert((what, source.clone(), span)) {
            return;
        }
        out.extend(refusal(what, &source, span));
        if what != "image source" {
            return;
        }
        let Some(path) = svg_path(&source) else {
            return;
        };
        let result = images
            .entry(path.to_owned())
            .or_insert_with(|| image_svg(root, path, reads.as_deref_mut()));
        let diagnostic = |reason: &str, fix: &str| LowerError {
            id: "lower-image-svg",
            message: format!("image source `{source}` on native hosts: {reason}. To fix it, {fix}"),
            span,
        };
        match result {
            Ok(reasons) => warnings.extend(reasons.iter().map(|reason| diagnostic(
                reason, "rewrite the named construct as static SVG shapes or use a raster image; use inline SVG for animation",
            ))),
            Err(reason) => {
                let target = if native { &mut out } else { &mut warnings };
                target.push(diagnostic(
                    &format!("the SVG parser refuses this file: {reason}"),
                    "correct the SVG or use a raster image",
                ));
            }
        }
    });
    (out, warnings)
}

/// Complete SVG paths in image results, in source order.
pub fn image_svg_paths(file: &File) -> Vec<String> {
    SvgImages::collect(file).paths
}

/// A direct source keeps its diagnostics even if another image selects
/// the same file through a match or a list.
#[derive(Default)]
pub struct SvgImages {
    paths: Vec<String>,
    direct: HashMap<String, bool>,
}

impl SvgImages {
    /// Collect complete paths without enumerating the app's files.
    pub fn collect(file: &File) -> Self {
        let expanded = contract_syntax::expand(file).unwrap_or_default();
        let mut scope = Scope {
            component: &expanded.root,
            items: Vec::new(),
        };
        let mut images = Self::default();
        scope.nodes(&expanded.root.view, &mut |expr, direct| {
            let Some(source) = literal(expr) else { return };
            let Some(path) = svg_path(&source) else {
                return;
            };
            images
                .direct
                .entry(path.to_owned())
                .and_modify(|required| *required |= direct)
                .or_insert_with(|| {
                    images.paths.push(path.to_owned());
                    direct
                });
        });
        images
    }

    /// The source graph also watches missing files. A link encountered
    /// through a match or a list must resolve inside the app.
    pub fn paths<'a>(&'a self, root: &'a Path) -> impl Iterator<Item = &'a Path> {
        self.paths.iter().filter_map(move |path| {
            let relative = Path::new(path);
            (self.direct[path] || inside_app(root, relative)).then_some(relative)
        })
    }

    /// Only a direct source can make an invalid SVG a build error.
    pub fn direct(&self, path: &Path) -> bool {
        path.to_str()
            .is_some_and(|s| self.direct.get(s) == Some(&true))
    }
}

fn inside_app(root: &Path, relative: &Path) -> bool {
    let mut path = root.to_owned();
    for part in relative {
        path.push(part);
        if path.is_symlink() {
            let (Ok(target), Ok(app)) = (path.canonicalize(), root.canonicalize()) else {
                return false;
            };
            if !target.starts_with(app) {
                return false;
            }
        }
    }
    true
}

fn literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Str(s, _) => Some(s.clone()),
        Expr::Template(parts, _) => crate::symbols::constant(parts),
        _ => None,
    }
}

/// Only a use of the bound item as an image source selects the list's entries.
/// Other bindings hide an outer name, even if their values are unknown.
struct Scope<'a> {
    component: &'a Component,
    items: Vec<(&'a str, &'a [Expr])>,
}

impl<'a> Scope<'a> {
    fn list(&self, value: &'a Expr) -> &'a [Expr] {
        let value = match value {
            Expr::Ident(name, _) if !self.items.iter().any(|(local, _)| local == name) => self
                .component
                .states
                .iter()
                .chain(&self.component.derives)
                .find(|b| b.name == *name)
                .map(|b| &b.expr),
            _ => Some(value),
        };
        match value {
            Some(Expr::List(entries, _)) => entries,
            _ => &[],
        }
    }

    fn at(&self, subject: &'a Expr) -> &'a [Expr] {
        match subject {
            Expr::Call(name, args, _) if name == "at" && args.len() == 2 => self.list(&args[0]),
            _ => &[],
        }
    }

    fn nodes(&mut self, nodes: &'a [Node], visit: &mut impl FnMut(&Expr, bool)) {
        for node in nodes {
            media(node, |what, value| {
                if what == "image source" {
                    self.results(value, true, visit);
                }
            });
            for (children, binds) in node.scoped_child_lists() {
                if children.is_empty() {
                    continue;
                }
                let depth = self.items.len();
                for name in binds.iter() {
                    let entries = match node {
                        Node::Each { var, list, .. } if var == name => self.list(list),
                        Node::Match { subject, .. } => self.at(subject),
                        _ => &[],
                    };
                    self.items.push((name, entries));
                }
                self.nodes(children, visit);
                self.items.truncate(depth);
            }
        }
    }

    /// A condition or match subject can mention a file without displaying it.
    fn results(&mut self, e: &'a Expr, direct: bool, visit: &mut impl FnMut(&Expr, bool)) {
        let direct = match e {
            Expr::Ternary(..) | Expr::Let { .. } => direct,
            Expr::Match { .. } | Expr::EnumMatch { outcome: None, .. } => false,
            Expr::Ident(name, _) => {
                if let Some((_, entries)) = self.items.iter().rev().find(|(local, _)| local == name)
                {
                    for entry in *entries {
                        visit(entry, false);
                    }
                }
                return;
            }
            _ => return visit(e, direct),
        };
        // The first operand is the condition, subject or let initializer.
        for (result, binds) in e.scoped_operands().skip(1) {
            let depth = self.items.len();
            for name in binds.iter() {
                let entries = match e {
                    Expr::Match { subject, .. } => self.at(subject),
                    _ => &[],
                };
                self.items.push((name, entries));
            }
            self.results(result, direct, visit);
            self.items.truncate(depth);
        }
    }
}

fn sources(view: &[Node], mut visit: impl FnMut(&'static str, String, Span)) {
    for node in Node::walk(view) {
        media(node, |what, value| {
            literals(value, &mut |source, span| visit(what, source, span))
        });
    }
}

fn media<'a>(node: &'a Node, mut source: impl FnMut(&'static str, &'a Expr)) {
    let Node::Element {
        tag,
        positional,
        attrs,
        ..
    } = node
    else {
        return;
    };
    let what = match tag.as_str() {
        "image" => "image source",
        "video" => "video source",
        "audio" => "audio source",
        _ => return,
    };
    if let Some(value) = positional.first() {
        source(what, value);
    }
    if matches!(tag.as_str(), "video" | "audio") {
        for a in attrs {
            match a.name.as_str() {
                "src" => source(what, &a.value),
                "poster" => source("video poster", &a.value),
                _ => {}
            }
        }
    }
}

fn svg_path(source: &str) -> Option<&str> {
    let path = source.trim_start_matches("./");
    (exact_plan::is_portable_asset_path(path)
        && path.to_ascii_lowercase().ends_with(".svg")
        && path
            .split_once('/')
            .is_some_and(|(dir, _)| BUNDLED.contains(&dir)))
    .then_some(path)
}

/// A literal SVG under a bundled folder; remote, mutable and computed
/// sources and files unavailable at build are the host's to check at run time.
fn image_svg(
    root: &Path,
    path: &str,
    reads: Option<&mut crate::LowerReads>,
) -> Result<Vec<String>, String> {
    let path = root.join(path);
    let read = std::fs::read(&path);
    if let Some(reads) = reads {
        let digest = read.as_deref().ok().map(crate::cx::digest);
        reads.assets.push(crate::cx::AssetRead::Svg(path, digest));
    }
    let Ok(bytes) = read else {
        return Ok(Vec::new());
    };
    // Native loaders identify raster formats by bytes, regardless of the suffix.
    if raster(&bytes) {
        return Ok(Vec::new());
    }
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    exact_svg_file::parse(&text)
        .map(|document| document.warnings)
        .map_err(|e| e.to_string())
}

fn raster(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || bytes.starts_with(b"BM")
        || bytes.starts_with(b"II*\0")
        || bytes.starts_with(b"MM\0*")
        || bytes.starts_with(b"\0\0\x01\0")
        || (bytes.get(4..8) == Some(b"ftyp")
            && matches!(
                bytes.get(8..12),
                Some(b"avif" | b"avis" | b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1")
            ))
}

/// The literal strings `e` can be: a string, a template of literals, either
/// arm of a choice.
fn literals(e: &Expr, visit: &mut impl FnMut(String, Span)) {
    match e {
        Expr::Ternary(_, a, b, _) => {
            literals(a, visit);
            literals(b, visit);
        }
        Expr::Let { body, .. } => literals(body, visit),
        _ => {
            if let Some(s) = literal(e) {
                visit(s, e.span());
            }
        }
    }
}

/// The refusal for one literal source, when it is a relative file path
/// whose first folder is not one the build bundles.
fn refusal(what: &str, source: &str, span: Span) -> Option<LowerError> {
    if !is_outside(source) {
        return None;
    }
    let name = source.rsplit(['/', '\\']).next().unwrap_or(source);
    // `Assets/` resolves on a Mac's case-insensitive volume and nowhere
    // case-sensitive (Linux, a web server): the folder's own spelling.
    let first = source.split('/').find(|s| !s.is_empty() && *s != ".");
    let message = match first.and_then(|f| BUNDLED.iter().find(|b| b.eq_ignore_ascii_case(f) && **b != f)) {
        Some(folder) => format!(
            "{what} `{source}` spells the {folder}/ folder in another case, which a case-sensitive file system (Linux, a web server) does not find; write it \"{folder}/…\" in lowercase"
        ),
        None => format!(
            "{what} `{source}` is outside assets/, the folder every host ships the app's pictures and media from; move the file under assets/ and write \"assets/{name}\""
        ),
    };
    Some(LowerError {
        id: "lower-asset-path",
        message,
        span,
    })
}

/// A relative file path (it has a folder or an extension) that leaves the
/// app or starts outside [`BUNDLED`]. A scheme (`https:`, `symbol:`,
/// `data:`, a package's), a host path (`/…`) and a bare word are not. Folders
/// are `/`-separated on every host, as for fonts and sounds
/// (`exact_plan::is_portable_asset_path`), so a backslash is outside.
fn is_outside(source: &str) -> bool {
    let scheme = source.split_once(':').is_some_and(|(s, _)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    if source.is_empty() || scheme || source.starts_with('/') || !source.contains(['/', '.', '\\'])
    {
        return false;
    }
    if source.contains('\\') || source.split('/').any(|s| s == "..") {
        return true;
    }
    let mut folders = source.split('/').filter(|s| !s.is_empty() && *s != ".");
    let first = folders.next();
    // `assets/` itself, with no file under it, names nothing either.
    !(first.is_some_and(|f| BUNDLED.contains(&f)) && folders.next().is_some())
}

#[cfg(test)]
mod tests {
    use super::is_outside;

    #[test]
    fn a_literal_file_outside_assets_is_refused_and_urls_and_bundled_paths_are_not() {
        for outside in [
            "public/logo.png",
            "logo.png",
            "./public/logo.png",
            "images/a/b.jpg",
            "assets/../public/logo.png",
            "../logo.png",
            "src/assets/logo.png",
            "public/clip.mp4",
            "assets\\logo.png",
            "assets/..",
        ] {
            assert!(is_outside(outside), "{outside} ships");
        }
        for fine in [
            "assets/logo.png",
            "./assets/logo.png",
            "assets/icons/star.svg",
            "deck/slide.png",
            "https://example.com/logo.png",
            "http://example.com/a.png",
            "symbol:heart",
            "symbol:sf/heart.text.square",
            "data:image/png;base64,iVBORw0",
            "app:/tmp/frame.jpg",
            "blob:abc",
            "/assets/photo.jpg",
            "gear",
            "",
        ] {
            assert!(!is_outside(fine), "{fine} is refused");
        }
    }
}
