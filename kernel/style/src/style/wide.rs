//! Colours in their own spaces (LLP 1100 D2), alone or as a half of
//! `light-dark()`, interned as `ColorValue::Wide(id)`.

use super::{Color, ColorValue};
use exact_color::{Space, Wide};
use std::sync::Arc;

/// One colour, or a `light-dark()` pair with at least one wide half.
#[derive(Debug, PartialEq)]
pub struct WideValue {
    /// The colour, or the light half.
    pub light: Wide,
    /// The dark half of a `light-dark()` pair.
    pub dark: Option<Wide>,
    /// CSS's serialisation.
    pub text: Box<str>,
    /// Whether each authored half uses modern syntax (CSS interpolation).
    pub modern: [bool; 2],
}

impl WideValue {
    /// The half an appearance uses.
    pub fn half(&self, dark: bool) -> Wide {
        match (dark, self.dark) {
            (true, Some(d)) => d,
            _ => self.light,
        }
    }

    /// The 8-bit sRGB clip.
    pub fn fallback(&self) -> ColorValue {
        let clip = |w: Wide| {
            let c = w.srgb8();
            Color::rgba(c.r, c.g, c.b, (c.a * 255.0).round() as u8)
        };
        match self.dark {
            Some(d) => ColorValue::LightDark(clip(self.light), clip(d)),
            None => ColorValue::Fixed(clip(self.light)),
        }
    }
}

/// What this host can show, when not every colour (LLP 1100 D1): others
/// are refused as invalid.
static AVAILABLE: std::sync::OnceLock<fn(&Wide) -> bool> = std::sync::OnceLock::new();

/// Set once at boot by a host that shows only some colours.
pub fn set_available(shows: fn(&Wide) -> bool) {
    let _ = AVAILABLE.set(shows);
}

/// Whether this host shows only some colours; then it shows no profile's
/// colour either (LLP 1100 D10).
pub fn limited() -> bool {
    AVAILABLE.get().is_some()
}

/// Bounds colours a data source writes at run time.
const WIDE_CAP: usize = 4096;

/// An interned wide colour by id; `None` for an id whose slot was swept
/// and reused (a stale id).
pub fn wide(id: u16) -> Option<Arc<WideValue>> {
    let found = table().ok()?.get(id);
    if found.is_none() {
        stale(id);
    }
    found
}

/// Where a reader finds a wide colour by id: the table ([`wide`]), or
/// values captured with what holds the ids ([`Values::get`]).
pub type Lookup<'a> = &'a dyn Fn(u16) -> Option<Arc<WideValue>>;

/// The wide colours some ids named when captured, by value: what a host
/// keeps beside paint it retains with ids in it (a gradient, whose ramp
/// needs each stop's exact colour), so it holds no slot (LLP 1121 stage 4).
/// After a sweep the ids mean nothing to the table; the paint reads its own
/// stops through [`get`](Self::get) and nothing else.
#[derive(Debug, Clone, Default)]
pub struct Values(Box<[(u16, Arc<WideValue>)]>);

impl Values {
    /// The values of each wide colour among `colors`, as the table holds
    /// them now.
    pub fn of(colors: impl IntoIterator<Item = ColorValue>) -> Values {
        let mut out: Vec<(u16, Arc<WideValue>)> = Vec::new();
        for c in colors {
            if let ColorValue::Wide(id) = c {
                if !out.iter().any(|(i, _)| *i == id) {
                    if let Some(v) = wide(id) {
                        out.push((id, v));
                    }
                }
            }
        }
        Values(out.into())
    }

    /// The value `id` named when captured.
    pub fn get(&self, id: u16) -> Option<Arc<WideValue>> {
        self.0
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, v)| v.clone())
    }
}

/// A legacy colour that is its bytes, as written.
fn bytes(c: exact_color::Rgba8) -> Wide {
    Wide::new(
        Space::Srgb,
        [c.r, c.g, c.b].map(|v| f64::from(v) / 255.0),
        c.a,
    )
}

/// Write `#rrggbbaa`, as a legacy half is written back.
fn write_hex(out: &mut String, c: exact_color::Rgba8) {
    use std::fmt::Write as _;
    let _ = write!(
        out,
        "#{:02x}{:02x}{:02x}{:02x}",
        c.r,
        c.g,
        c.b,
        (c.a * 255.0).round() as u8
    );
}

enum ParsedHalf {
    Wide(Wide),
    Legacy {
        rgba: exact_color::Rgba8,
        wide: Wide,
        unrounded: bool,
    },
}

impl ParsedHalf {
    fn parse(text: &str) -> Option<Self> {
        match exact_color::parse(text)? {
            exact_color::Parsed::Wide(w) => Some(Self::Wide(w)),
            exact_color::Parsed::Legacy(rgba, wide) => {
                let unrounded = wide != bytes(rgba);
                Some(Self::Legacy {
                    rgba,
                    wide,
                    unrounded,
                })
            }
            exact_color::Parsed::Current => None,
        }
    }

    fn is_modern(&self) -> bool {
        matches!(self, Self::Wide(_))
    }

    fn is_unrounded(&self) -> bool {
        matches!(
            self,
            Self::Legacy {
                unrounded: true,
                ..
            }
        )
    }

    fn wide(&self) -> Wide {
        match *self {
            Self::Wide(w) | Self::Legacy { wide: w, .. } => w,
        }
    }

    fn write_css(&self, raw: &str, out: &mut String) {
        match *self {
            Self::Legacy {
                rgba,
                unrounded: false,
                ..
            } => write_hex(out, rgba),
            Self::Legacy {
                unrounded: true, ..
            } => {
                for ch in raw.chars() {
                    out.push(ch.to_ascii_lowercase());
                }
            }
            Self::Wide(w) => out.push_str(&w.css()),
        }
    }
}

/// A legacy colour, or a `light-dark()` of two, whose bytes are not all a
/// gradient's interpolation reads (CSS Color 4 §12): an `rgb()`, `hsl()` or
/// `hwb()` with a `none`, a fraction of a byte, or hsl or hwb components (a
/// gray's written hue), interned as written. `None` for any other, which its
/// bytes give exactly.
pub fn parse_written(text: &str) -> Option<ColorValue> {
    intern(text, true)
}

/// A modern colour, or a `light-dark()` with a modern half, interned.
pub fn parse_wide(text: &str) -> Option<ColorValue> {
    intern(text, false)
}

/// What [`parse_wide`] interns, or with `legacy`, what [`parse_written`] does.
fn intern(text: &str, legacy: bool) -> Option<ColorValue> {
    let text = text.trim();
    let (light, dark, canonical, modern) = if let Some(inner) = text
        .strip_prefix("light-dark(")
        .and_then(|t| t.strip_suffix(')'))
    {
        let comma = super::top_level_comma(inner)?;
        let (a, b) = (inner[..comma].trim(), inner[comma + 1..].trim());
        let pa = ParsedHalf::parse(a)?;
        let pb = ParsedHalf::parse(b)?;
        let wanted = if legacy {
            !pa.is_modern() && !pb.is_modern() && (pa.is_unrounded() || pb.is_unrounded())
        } else {
            pa.is_modern() || pb.is_modern()
        };
        if !wanted {
            return None;
        }
        let mut canonical = String::with_capacity(text.len() + 8);
        canonical.push_str("light-dark(");
        pa.write_css(a, &mut canonical);
        canonical.push_str(", ");
        pb.write_css(b, &mut canonical);
        canonical.push(')');
        (
            pa.wide(),
            Some(pb.wide()),
            canonical,
            [pa.is_modern(), pb.is_modern()],
        )
    } else {
        let parsed = ParsedHalf::parse(text)?;
        match parsed {
            ParsedHalf::Wide(w) if !legacy => (w, None, w.css(), [true; 2]),
            ParsedHalf::Legacy {
                wide: w,
                unrounded: true,
                ..
            } if legacy => (w, None, text.to_ascii_lowercase(), [false; 2]),
            _ => return None,
        }
    };
    if let Some(shows) = AVAILABLE.get() {
        if !shows(&light) || dark.is_some_and(|d| !shows(&d)) {
            return None;
        }
    }
    let mut table = table().ok()?;
    let interned = table.intern_by(canonical, |text| WideValue {
        light,
        dark,
        text,
        modern,
    });
    drop(table);
    interned.map(ColorValue::Wide)
}

pub use marks::{coloured, Colors, Settle};
pub use reclaim::{refusals, used, Batch, Holder, Keep, WideMark, GRACE, SPAN};
use reclaim::{stale, table};

mod marks;
mod reclaim;
