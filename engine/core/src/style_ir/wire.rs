use super::*;

pub(super) const DISPLAYS: [Display; 4] =
    [Display::Block, Display::Flex, Display::None, Display::Grid];
pub(super) const ALIGNS: [Align; 7] = [
    Align::Start,
    Align::Center,
    Align::End,
    Align::Stretch,
    Align::FlexStart,
    Align::FlexEnd,
    Align::Baseline,
];
pub(super) const DIRS: [Direction; 2] = [Direction::Ltr, Direction::Rtl];

impl FlexDirection {
    pub(super) const BY_TAG: [Self; 4] = [
        Self::Row,
        Self::Column,
        Self::RowReverse,
        Self::ColumnReverse,
    ];
}

impl StyleValue {
    /// The scene identity of a closed border width or style, preserved at equal geometry.
    pub fn edge_scalar(self) -> Option<u32> {
        match self {
            Self::Factor(bits) | Self::OverlayWidth(bits) => Some(bits),
            Self::Keyword(k) => Some(k.into()),
            // Negative widths are invalid and u32::MAX denotes a cleared declaration.
            Self::Hairline => Some((-1f32).to_bits()),
            _ => None,
        }
    }
}

// SIR1, rule count, body length; each declaration has a u16 byte length.
// All operands are packed little-endian values and are read without casts.
fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], CoreFault> {
    input.split_off(..len).ok_or(MalformedStyle)
}
fn bytes<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], CoreFault> {
    take(input, N)?.try_into().map_err(|_| MalformedStyle)
}
fn byte(input: &mut &[u8]) -> Result<u8, CoreFault> {
    Ok(bytes::<1>(input)?[0])
}
fn short(input: &mut &[u8]) -> Result<u16, CoreFault> {
    Ok(u16::from_le_bytes(bytes(input)?))
}
fn u32_le(input: &mut &[u8]) -> Result<u32, CoreFault> {
    Ok(u32::from_le_bytes(bytes(input)?))
}
fn i32_le(input: &mut &[u8]) -> Result<i32, CoreFault> {
    Ok(i32::from_le_bytes(bytes(input)?))
}
fn read_value(tag: u8, input: &mut &[u8]) -> Result<StyleValue, CoreFault> {
    use StyleValue as V;
    #[inline]
    fn pick<T: Copy>(table: &[T], input: &mut &[u8]) -> Result<T, CoreFault> {
        table
            .get(byte(input)? as usize)
            .copied()
            .ok_or(MalformedStyle)
    }
    fn edges(input: &mut &[u8]) -> Result<[u16; 4], CoreFault> {
        Ok([short(input)?, short(input)?, short(input)?, short(input)?])
    }
    Ok(match tag {
        1 => V::Length(i32_le(input)?),
        30 => V::ControllerMargin(i32_le(input)?),
        33 => V::ControllerPadding(i32_le(input)?, i32_le(input)?),
        2 => V::Percent(i32_le(input)?),
        3 => V::Auto,
        4 => V::Color(u32_le(input)?),
        5 => V::Display(pick(&DISPLAYS, input)?),
        6 => V::FlexDirection(pick(&FlexDirection::BY_TAG, input)?),
        7 => V::Align(pick(&ALIGNS, input)?),
        8 => V::Direction(pick(&DIRS, input)?),
        12 => V::Keyword(short(input)?),
        14 => V::NamedFont(short(input)?),
        29 => V::LengthRamp(byte(input)?),
        28 => V::CappedFont(short(input)?, u32_le(input)?),
        15 => V::HeadingWeight,
        32 => V::Hairline,
        18 => V::ColorRole(byte(input)?),
        19 => V::ColorPair([u32_le(input)?, u32_le(input)?]),
        16 => V::Em(u32_le(input)?),
        17 => V::Points(u32_le(input)?),
        20 => V::GridColumns(u32_le(input)?),
        21 => V::Integer(u32_le(input)?),
        22 => V::Inset(InsetLength {
            edge: byte(input)?,
            adjustment: i32_le(input)?,
        }),
        23 => V::Ratio([u32_le(input)?, u32_le(input)?]),
        24 => V::AutoRatio([u32_le(input)?, u32_le(input)?]),
        25 => V::Math(u32_le(input)?),
        31 => V::MathPx(short(input)?, bytes(input)?),
        26 => V::Rem(u32_le(input)?),
        27 => V::GridPlacement([u32_le(input)?, u32_le(input)?]),
        13 => V::Factor(u32_le(input)?),
        34 => V::OverlayWidth(u32_le(input)?),
        35 => V::SafePadding(edges(input)?),
        36 => V::SafeAdjustment(short(input)?, edges(input)?.map(|e| e as i16)),
        37 => V::ControllerAdjustment(short(input)?, edges(input)?.map(|e| e as i16)),
        9 if byte(input)? == 1 => V::Calc(CalcExpr {
            length: i32_le(input)?,
            basis_points: i32_le(input)?,
        }),
        _ => return Err(MalformedStyle),
    })
}
#[inline]
fn read_selector_body(r: &mut &[u8]) -> Result<Selector, CoreFault> {
    let flags = byte(r)?;
    if flags & !15 != 0 {
        return Err(MalformedStyle);
    }
    Ok(Selector {
        hover: flags & 1 != 0,
        focus: flags & 2 != 0,
        last_child: flags & 4 != 0,
        attribute: (flags & 8 != 0)
            .then(|| Ok::<_, CoreFault>((short(r)?, short(r)?)))
            .transpose()?,
    })
}
fn read_rule(input: &mut &[u8]) -> Result<StyleRule, CoreFault> {
    let n = short(input)?;
    let mut r = take(input, usize::from(n))?;
    let specificity = short(&mut r)?;
    let order = u32_le(&mut r)?;
    let property = StylePropId(short(&mut r)?);
    let selector = read_selector_body(&mut r)?;
    let operand = match byte(&mut r)? {
        10 => StyleOperand::Var {
            token: short(&mut r)?,
            fallback: match byte(&mut r)? {
                0 => None,
                t => Some(read_value(t, &mut r)?),
            },
        },
        11 => StyleOperand::Implied(read_value(byte(&mut r)?, &mut r)?),
        tag => StyleOperand::Value(read_value(tag, &mut r)?),
    };
    if !r.is_empty() {
        return Err(MalformedStyle);
    }
    let rule = StyleRule {
        selector,
        specificity,
        order,
        property,
        operand,
    };
    rule.validate()?;
    Ok(rule)
}
fn write_value(out: &mut Vec<u8>, value: StyleValue) {
    use StyleValue as V;
    fn word(out: &mut Vec<u8>, tag: u8, bits: u32) {
        out.push(tag);
        out.extend_from_slice(&bits.to_le_bytes());
    }
    fn pair(out: &mut Vec<u8>, tag: u8, a: u32, b: u32) {
        word(out, tag, a);
        out.extend_from_slice(&b.to_le_bytes());
    }
    fn short_value(out: &mut Vec<u8>, tag: u8, v: u16) {
        out.push(tag);
        out.extend_from_slice(&v.to_le_bytes());
    }
    match value {
        V::Length(x) => word(out, 1, x as u32),
        V::ControllerMargin(x) => word(out, 30, x as u32),
        V::ControllerPadding(a, b) => pair(out, 33, a as u32, b as u32),
        V::Percent(x) => word(out, 2, x as u32),
        V::Auto => out.push(3),
        V::Color(x) => word(out, 4, x),
        V::Display(d) => out.extend_from_slice(&[5, d as u8]),
        V::FlexDirection(d) => out.extend_from_slice(&[6, d as u8]),
        V::Align(a) => out.extend_from_slice(&[7, a as u8]),
        V::Direction(d) => out.extend_from_slice(&[8, d as u8]),
        V::Keyword(k) => short_value(out, 12, k),
        V::LengthRamp(id) => out.extend_from_slice(&[29, id]),
        V::NamedFont(id) => short_value(out, 14, id),
        V::CappedFont(id, bits) => {
            short_value(out, 28, id);
            out.extend_from_slice(&bits.to_le_bytes());
        }
        V::HeadingWeight => out.push(15),
        V::Hairline => out.push(32),
        V::ColorRole(id) => out.extend_from_slice(&[18, id]),
        V::ColorPair([a, b]) => pair(out, 19, a, b),
        V::Em(bits) => word(out, 16, bits),
        V::Points(bits) => word(out, 17, bits),
        V::Inset(inset) => {
            out.extend_from_slice(&[22, inset.edge]);
            out.extend_from_slice(&inset.adjustment.to_le_bytes());
        }
        V::GridColumns(id) => word(out, 20, id),
        V::Integer(id) => word(out, 21, id),
        V::Factor(bits) => word(out, 13, bits),
        V::OverlayWidth(x) => word(out, 34, x),
        V::SafePadding(edges) => {
            out.push(35);
            out.extend(edges.into_iter().flat_map(u16::to_le_bytes));
        }
        V::SafeAdjustment(bits, edges) | V::ControllerAdjustment(bits, edges) => {
            let controller = matches!(value, V::ControllerAdjustment(..));
            short_value(out, 36 + u8::from(controller), bits);
            out.extend(edges.into_iter().flat_map(i16::to_le_bytes));
        }
        V::Calc(c) => {
            out.extend_from_slice(&[9, 1]);
            out.extend_from_slice(&c.length.to_le_bytes());
            out.extend_from_slice(&c.basis_points.to_le_bytes());
        }
        V::Ratio([w, h]) => pair(out, 23, w, h),
        V::AutoRatio([w, h]) => pair(out, 24, w, h),
        V::Math(id) => word(out, 25, id),
        V::MathPx(id, bits) => {
            short_value(out, 31, id);
            out.extend_from_slice(&bits);
        }
        V::Rem(bits) => word(out, 26, bits),
        V::GridPlacement([a, b]) => pair(out, 27, a, b),
    }
}
// The sorted inverse index follows the declarations. Each entry contains an
// input code and a zero-based rule ordinal. Both are little-endian u32s.
fn input_code(input: Input) -> u32 {
    match input {
        Input::Hover => 0,
        Input::Focus => 1,
        Input::Last => 2,
        Input::Attribute(k) => 0x10000 + u32::from(k),
    }
}
fn subscription(entry: &[u8]) -> Result<(Input, usize), CoreFault> {
    let mut cursor = entry;
    let code = u32::from_le_bytes(bytes(&mut cursor)?);
    let input = match code {
        0 => Input::Hover,
        1 => Input::Focus,
        2 => Input::Last,
        0x10000..=0x1ffff => Input::Attribute(code as u16),
        _ => return Err(MalformedStyle),
    };
    Ok((input, u32::from_le_bytes(bytes(&mut cursor)?) as usize))
}
fn indexed(index: &[u8], target: (Input, usize)) -> Result<bool, CoreFault> {
    let (mut low, mut high) = (0, index.len() / 8);
    while low < high {
        let mid = low + (high - low) / 2;
        match subscription(&index[mid * 8..])?.cmp(&target) {
            core::cmp::Ordering::Less => low = mid + 1,
            core::cmp::Ordering::Greater => high = mid,
            core::cmp::Ordering::Equal => return Ok(true),
        }
    }
    Ok(false)
}
fn read_selector(input: &mut &[u8]) -> Result<Selector, CoreFault> {
    let n = short(input)?;
    let mut r = take(input, usize::from(n))?;
    let _ = take(&mut r, 8)?;
    read_selector_body(&mut r)
}
impl StyleIr {
    pub fn encode(&self) -> Result<Vec<u8>, CoreFault> {
        let mut out = Vec::new();
        // Leave a full record for the last reservation even in a one-rule style.
        const RECORD: usize = 32;
        let estimated = if self.rules.is_empty() {
            12
        } else {
            (12 + RECORD)
                .saturating_add((self.rules.len() - 1).saturating_mul(18))
                .saturating_add(self.subscriptions.len().saturating_mul(8))
        };
        out.try_reserve(estimated)?;
        out.extend_from_slice(b"SIR1");
        out.extend_from_slice(
            &u32::try_from(self.rules.len())
                .map_err(|_| MalformedStyle)?
                .to_le_bytes(),
        );
        out.extend_from_slice(&[0; 4]);
        for rule in &self.rules {
            out.try_reserve(RECORD)?;
            let start = out.len();
            out.extend_from_slice(&[0; 2]);
            out.extend_from_slice(&rule.specificity.to_le_bytes());
            out.extend_from_slice(&rule.order.to_le_bytes());
            out.extend_from_slice(&rule.property.0.to_le_bytes());
            let s = rule.selector;
            out.push(
                u8::from(s.hover)
                    | u8::from(s.focus) << 1
                    | u8::from(s.last_child) << 2
                    | u8::from(s.attribute.is_some()) << 3,
            );
            if let Some((k, v)) = s.attribute {
                out.extend_from_slice(&k.to_le_bytes());
                out.extend_from_slice(&v.to_le_bytes());
            }
            match rule.operand {
                StyleOperand::Value(v) => write_value(&mut out, v),
                StyleOperand::Implied(v) => {
                    out.push(11);
                    write_value(&mut out, v);
                }
                StyleOperand::Var { token, fallback } => {
                    out.push(10);
                    out.extend_from_slice(&token.to_le_bytes());
                    if let Some(v) = fallback {
                        write_value(&mut out, v);
                    } else {
                        out.push(0);
                    }
                }
            }
            let len = (out.len() - start - 2) as u16;
            out[start..start + 2].copy_from_slice(&len.to_le_bytes());
        }
        out.try_reserve(self.subscriptions.len().saturating_mul(8))?;
        for &(input, rule) in &self.subscriptions {
            out.extend_from_slice(&input_code(input).to_le_bytes());
            out.extend_from_slice(&(rule as u32).to_le_bytes());
        }
        let len = u32::try_from(out.len() - 12).map_err(|_| MalformedStyle)?;
        out[8..12].copy_from_slice(&len.to_le_bytes());
        Ok(out)
    }
    pub(crate) fn validate(input: &[u8]) -> Result<(), CoreFault> {
        Self::read::<false>(input).map(drop)
    }

    pub fn decode(input: &[u8]) -> Result<Self, CoreFault> {
        Self::read::<true>(input)
    }

    // Plan preflight reads borrowed bytes without allocating. Decode keeps the
    // rules so it can check each subscription as it arrives.
    fn read<const DECODE: bool>(mut input: &[u8]) -> Result<Self, CoreFault> {
        if take(&mut input, 4)? != b"SIR1" {
            return Err(MalformedStyle);
        }
        let count = u32::from_le_bytes(bytes(&mut input)?) as usize;
        let len = u32::from_le_bytes(bytes(&mut input)?) as usize;
        // Each rule needs its length, rank, property, flags and at least one tag.
        if len != input.len() || count > len / 12 {
            return Err(MalformedStyle);
        }
        let mut rules = Vec::new();
        if DECODE {
            rules.try_reserve_exact(count)?;
        }
        let mut index = input;
        let mut expected = 0usize;
        let mut previous = None;
        for _ in 0..count {
            let rule = read_rule(&mut index)?;
            let rank = (rule.specificity, rule.order);
            if previous.is_some_and(|p| p > rank) {
                return Err(MalformedStyle);
            }
            previous = Some(rank);
            expected = expected
                .checked_add(rule.selector.inputs().count())
                .ok_or(MalformedStyle)?;
            if DECODE {
                rules.push(rule);
            }
        }
        if expected.checked_mul(8) != Some(index.len()) {
            return Err(MalformedStyle);
        }
        let mut subscriptions = Vec::new();
        if DECODE {
            subscriptions.try_reserve_exact(expected)?;
        }
        let mut previous = None;
        for entry in index.chunks_exact(8) {
            let sub = subscription(entry)?;
            if previous.is_some_and(|p| p >= sub) || sub.1 >= count {
                return Err(MalformedStyle);
            }
            previous = Some(sub);
            if DECODE {
                // Strict order excludes duplicates. With the exact count, membership
                // in the named rule proves that no selector input is missing.
                if !rules[sub.1].selector.inputs().any(|key| key == sub.0) {
                    return Err(MalformedStyle);
                }
                subscriptions.push(sub);
            }
        }
        if !DECODE && expected != 0 {
            for i in 0..count {
                for key in read_selector(&mut input)?.inputs() {
                    if !indexed(index, (key, i))? {
                        return Err(MalformedStyle);
                    }
                }
            }
        }
        Ok(Self {
            rules,
            subscriptions,
        })
    }

    /// Bounded binary `StyleIr` decode (`LLP 1210.000` D1.3, `1190/shipped-ir`):
    /// checks byte and rule ceilings before allocating or validating rules.
    pub fn decode_bounded(
        input: &[u8],
        max_bytes: usize,
        max_rules: usize,
    ) -> Result<Self, CoreFault> {
        if input.len() > max_bytes {
            return Err(CoreFault::BudgetExceeded);
        }
        if input.len() < 12 || &input[..4] != b"SIR1" {
            return Err(CoreFault::MalformedStyle);
        }
        let count = u32::from_le_bytes([input[4], input[5], input[6], input[7]]) as usize;
        if count > max_rules {
            return Err(CoreFault::BudgetExceeded);
        }
        Self::decode(input)
    }

    /// Strict bounded decode for untrusted `Sandboxed` (`X3WD`) widgets (16 KiB, 64 rules).
    pub fn decode_sandboxed(input: &[u8]) -> Result<Self, CoreFault> {
        Self::decode_bounded(input, 16_384, 64)
    }
}

#[test]
fn style_preflight_and_decode_agree_on_each_changed_bit() {
    let mut rule = StyleRule::initial_content_box();
    rule.selector.hover = true;
    rule.selector.attribute = Some((7, 3));
    let mut second = rule;
    second.selector = Selector {
        focus: true,
        ..Selector::default()
    };
    second.order = 1;
    let ir = StyleIr::compile(&[rule, second]).unwrap();
    let mut bytes = ir.encode().unwrap();
    assert_eq!(StyleIr::validate(&bytes), Ok(()));
    assert_eq!(StyleIr::decode(&bytes).unwrap(), ir);
    for bit in 0..8 * bytes.len() {
        bytes[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(
            StyleIr::validate(&bytes),
            StyleIr::decode(&bytes).map(drop),
            "bit {bit}"
        );
        bytes[bit / 8] ^= 1 << (bit % 8);
    }
}

#[test]
fn linked_lengths_round_trip_only_on_sizes_and_positions_with_a_finite_term() {
    let size = |id, px: f64| StyleValue::MathPx(id, px.to_le_bytes());
    let value = size(7, -17.375);
    let mut encoded = Vec::new();
    write_value(&mut encoded, value);
    assert_eq!(read_value(encoded[0], &mut &encoded[1..]), Ok(value));
    assert!(read_value(encoded[0], &mut &encoded[1..10]).is_err());
    for property in [
        StylePropId::HEIGHT,
        StylePropId::WIDTH,
        StylePropId::TOP,
        StylePropId::RIGHT,
        StylePropId::BOTTOM,
        StylePropId::LEFT,
        StylePropId::FONT_SIZE,
    ] {
        assert!(property.accepts(value));
    }
    assert!(!StylePropId::PAD_TOP.accepts(value));
    assert!(!StylePropId::WIDTH.accepts(size(0, 1.)));
    assert!(!StylePropId::WIDTH.accepts(size(1, f64::INFINITY)));
    assert!(core::mem::size_of::<StyleValue>() <= 12);
}

#[test]
fn controller_padding_requires_two_distances_and_a_side() {
    let value = StyleValue::ControllerPadding(1024, 1280);
    let mut encoded = Vec::new();
    write_value(&mut encoded, value);
    assert_eq!(read_value(encoded[0], &mut &encoded[1..]), Ok(value));
    assert!(read_value(encoded[0], &mut &encoded[1..8]).is_err());
    for side in [StylePropId::PAD_LEFT, StylePropId::PAD_RIGHT] {
        assert!(side.accepts(value));
        assert!(!side.accepts(StyleValue::ControllerPadding(-1, 0)));
        assert!(!side.accepts(StyleValue::ControllerPadding(0, -1)));
    }
    assert!(!StylePropId::PAD_TOP.accepts(value));
    assert!(!StylePropId::MARGIN_LEFT.accepts(value));
}
