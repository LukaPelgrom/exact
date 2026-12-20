//! Sheet heights shared by Contract and native plan admission.

/// One authored stop. Keep system identifiers distinct from equal fractions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detent {
    /// A point height above the bottom safe area.
    Points(f64),
    /// A percentage of the maximum height.
    Percent(f64),
    /// The system medium height.
    Medium,
    /// The system maximum height.
    Large,
    /// The intrinsic content height.
    Fit,
}

impl Detent {
    /// Parse a single word for both route declarations and dialog admission.
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "medium" => Some(Self::Medium),
            "large" => Some(Self::Large),
            "fit-content" => Some(Self::Fit),
            _ => {
                let percent = word.strip_suffix('%');
                let value = percent.unwrap_or(word).parse::<f64>().ok()?;
                if !value.is_finite() || value <= 0.0 {
                    return None;
                }
                match percent {
                    Some(_) if value > 100.0 => None,
                    Some(_) => Some(Self::Percent(value)),
                    None => Some(Self::Points(value)),
                }
            }
        }
    }

    fn height(self) -> Height {
        match self {
            Self::Medium => Height::Scaled(Unit::Percent, 50.0),
            Self::Large | Self::Percent(100.0) => Height::Maximum,
            Self::Fit => Height::Content,
            Self::Percent(v) => Height::Scaled(Unit::Percent, v),
            Self::Points(v) => Height::Scaled(Unit::Points, v),
        }
    }
}

#[derive(Clone, Copy)]
enum Height {
    Maximum,
    Content,
    Scaled(Unit, f64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Points,
    Percent,
    Content,
}

/// Whether a word names a valid detent.
pub fn detent_word(word: &str) -> bool {
    Detent::parse(word).is_some()
}

/// Order comparable route heights with maximum stops last. Preserve declaration
/// order among heights that can cross. Keep the declared index for selection.
pub fn route_order(words: &[alloc::string::String]) -> alloc::vec::Vec<(usize, Detent)> {
    let mut stops: alloc::vec::Vec<_> = words
        .iter()
        .enumerate()
        .filter_map(|(i, w)| Some((i, Detent::parse(w)?)))
        .collect();
    let mut units = stops.iter().filter_map(|(_, s)| match s.height() {
        Height::Maximum => None,
        Height::Content => Some(Unit::Content),
        Height::Scaled(unit, _) => Some(unit),
    });
    let first = units.next();
    let comparable = units.all(|u| Some(u) == first);
    stops.sort_by(|(_, a), (_, b)| match (a.height(), b.height()) {
        (Height::Maximum, Height::Maximum) => core::cmp::Ordering::Equal,
        (Height::Maximum, _) => core::cmp::Ordering::Greater,
        (_, Height::Maximum) => core::cmp::Ordering::Less,
        (Height::Scaled(_, x), Height::Scaled(_, y)) if comparable => x.total_cmp(&y),
        _ => core::cmp::Ordering::Equal,
    });
    stops
}

/// The first of a `navigationDetent`'s valid words that is not taller than
/// the one before it on every screen (LLP 1075.003 §9.13): UIKit takes
/// detents from shortest to tallest. A point height and a share of the
/// sheet's maximum (`medium`, which is half, or a percentage) cross on some
/// screen, so the words before `large` are of one kind and ascend; `large`,
/// the maximum, goes last, and `100%` is `large` (the same height, so one
/// of them only). `fit-content` has its own rule.
pub fn detent_out_of_order<'a>(words: &[&'a str]) -> Option<&'a str> {
    let mut last: Option<(Unit, f64)> = None;
    let mut large = false;
    for word in words {
        if large {
            return Some(word);
        }
        let (unit, height) = match Detent::parse(word)?.height() {
            Height::Maximum => {
                large = true;
                continue;
            }
            Height::Content => continue,
            Height::Scaled(unit, value) => (unit, value),
        };
        if last.is_some_and(|(kind, before)| kind != unit || height <= before) {
            return Some(word);
        }
        last = Some((unit, height));
    }
    None
}

/// Check a complete list, including the empty (unspecified) list.
pub fn validate(value: &str) -> Result<(), Error<'_>> {
    let words: alloc::vec::Vec<_> = value.split(' ').filter(|w| !w.is_empty()).collect();
    if let Some(word) = words.iter().copied().find(|w| !detent_word(w)) {
        return Err(Error::Word(word));
    }
    if words.contains(&"fit-content")
        && !matches!(words[..], ["fit-content"] | ["fit-content", "large"])
    {
        return Err(Error::Fit);
    }
    if let Some(word) = detent_out_of_order(&words) {
        return Err(Error::Order(word));
    }
    Ok(())
}

/// Why a sheet height list cannot be presented.
pub enum Error<'a> {
    /// An unknown height.
    Word(&'a str),
    /// The content height can only be followed by the maximum.
    Fit,
    /// This height need not exceed the previous one.
    Order(&'a str),
}
