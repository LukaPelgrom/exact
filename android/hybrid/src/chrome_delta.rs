//! Compact optional native top-bar chrome tail block (`"CHRM"`) for Android hybrid `delta_buf`.
//!
//! Emits **0 bytes** when native top bars are inactive and no bars were previously sent (`P9`).

#![cfg(exact_native)]

use crate::delta::rgba_to_argb;
use crate::entries_delta::EntryDeltaRow;
use exact_scene::{Authored, ButtonFace, Chrome, ChromeItem, Heading, Role, Snapshot, Text, TextColour};
use std::collections::{BTreeMap, HashMap};

/// Little-endian magic tag `"CHRM"` identifying the optional top-bar chrome tail block.
pub const CHROME_TAIL_MAGIC: u32 = 0x4D52_4843;

pub const ITEM_FLAG_DISABLED: u8 = 1 << 0;
pub const ITEM_FLAG_PROMINENT: u8 = 1 << 1;
pub const ITEM_FLAG_IS_BACK: u8 = 1 << 2;
pub const ITEM_FLAG_HAS_TINT: u8 = 1 << 3;
pub const ITEM_FLAG_HAS_POPUP: u8 = 1 << 4;

pub const BAR_FLAG_LARGE: u8 = 1 << 0;
pub const BAR_FLAG_PUSHED: u8 = 1 << 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeItemWire {
    pub node_id: u32,
    pub generation: u32,
    pub group_id: u32,
    pub flags: u8,
    pub tint_argb: u32,
    pub title: String,
    pub icon_vec: String,
    pub label: String,
    pub test_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeBarWire {
    pub route_node_id: u32,
    pub header_node_id: u32,
    pub scroll_node_id: u32,
    pub back_node_id: u32,
    pub back_generation: u32,
    pub bar_mode: u8,
    pub flags: u8,
    pub title_weight: u16,
    pub title: String,
    pub title_test_id: String,
    pub subtitle: String,
    pub subtitle_test_id: String,
    pub leading: Vec<ChromeItemWire>,
    pub trailing: Vec<ChromeItemWire>,
}

fn decode_chrome_spec(spec: &str) -> (&str, &str, &str) {
    fn take(s: &str) -> (&str, &str) {
        let Some((len_str, rest)) = s.split_once(':') else {
            return ("", "");
        };
        let Ok(len) = len_str.parse::<usize>() else {
            return ("", "");
        };
        if len > rest.len() || !rest.is_char_boundary(len) {
            return ("", "");
        }
        (&rest[..len], &rest[len..])
    }
    let (title, rest) = take(spec);
    let (symbol, rest) = take(rest);
    let (label, _) = take(rest);
    (title, symbol, label)
}

#[cfg(exact_canvas_images)]
fn find_symbol_vec_in_subtree(snapshot: &Snapshot, root: u32, fallback_symbol: &str) -> String {
    let mut stack = vec![root];
    let mut visited = 0usize;
    while let Some(id) = stack.pop() {
        visited += 1;
        if visited > 64 {
            break;
        }
        if let Some((img, src)) = snapshot.row::<exact_scene::ImageSource>(id) {
            if img.kind == 2 && !src.is_empty() {
                if let Some(encoded) = crate::symbols::encode_symbol(src) {
                    return encoded;
                }
            }
        }
        if let Some(item) = snapshot.item(id) {
            for &child in item.children.iter().rev() {
                stack.push(child);
            }
        }
    }
    if !fallback_symbol.is_empty() {
        if let Some(encoded) = crate::symbols::encode_symbol(fallback_symbol) {
            return encoded;
        }
    }
    String::new()
}

#[cfg(not(exact_canvas_images))]
fn find_symbol_vec_in_subtree(_snapshot: &Snapshot, _root: u32, _fallback_symbol: &str) -> String {
    String::new()
}

fn find_text_in_subtree(snapshot: &Snapshot, root: u32) -> String {
    let mut stack = vec![root];
    let mut visited = 0usize;
    while let Some(id) = stack.pop() {
        visited += 1;
        if visited > 64 {
            break;
        }
        if let Some((_, text)) = snapshot.row::<Text>(id) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        if let Some(item) = snapshot.item(id) {
            for &child in item.children.iter().rev() {
                stack.push(child);
            }
        }
    }
    String::new()
}

fn find_heading_test_id(
    snapshot: &Snapshot,
    header_id: u32,
    test_ids: &HashMap<u32, String>,
) -> String {
    let mut stack = vec![header_id];
    let mut visited = 0usize;
    while let Some(id) = stack.pop() {
        visited += 1;
        if visited > 64 {
            break;
        }
        let is_heading = snapshot.row::<Heading>(id).is_some()
            || snapshot
                .row::<Authored>(id)
                .is_some_and(|(a, _)| a.role == Role::Heading as u32);
        if is_heading {
            if let Some(tid) = test_ids.get(&id) {
                return tid.clone();
            }
        }
        if let Some(item) = snapshot.item(id) {
            for &child in item.children.iter().rev() {
                stack.push(child);
            }
        }
    }
    String::new()
}

fn resolve_item_tint(
    snapshot: &Snapshot,
    item_id: u32,
    host_dark: bool,
    ignore_colour_scope: bool,
    #[cfg(exact_dynamic_colours)] palette: Option<&crate::dynamic_colours::DynamicPalette>,
) -> Option<u32> {
    let dark = crate::material::effective_dark(snapshot, item_id, host_dark, ignore_colour_scope);
    #[allow(unused_mut)]
    let mut color = snapshot
        .row::<TextColour>(item_id)
        .map(|(c, _)| rgba_to_argb(if dark { c.dark } else { c.light }));
    #[cfg(exact_dynamic_colours)]
    {
        crate::dynamic_colours::apply_text_roles(
            snapshot,
            item_id,
            dark,
            host_dark,
            palette,
            false,
            &mut color,
        );
    }
    if color.is_some() {
        return color;
    }
    if let Some(item) = snapshot.item(item_id) {
        for &child in &item.children {
            let child_dark =
                crate::material::effective_dark(snapshot, child, host_dark, ignore_colour_scope);
            #[allow(unused_mut)]
            let mut child_color = snapshot
                .row::<TextColour>(child)
                .map(|(c, _)| rgba_to_argb(if child_dark { c.dark } else { c.light }));
            #[cfg(exact_dynamic_colours)]
            {
                crate::dynamic_colours::apply_text_roles(
                    snapshot,
                    child,
                    child_dark,
                    host_dark,
                    palette,
                    false,
                    &mut child_color,
                );
            }
            if child_color.is_some() {
                return child_color;
            }
        }
    }
    None
}

fn build_item_wire(
    snapshot: &Snapshot,
    node_id: u32,
    spec_title: &str,
    spec_symbol: &str,
    spec_label: &str,
    disabled: bool,
    is_back: bool,
    host_dark: bool,
    ignore_colour_scope: bool,
    test_ids: &HashMap<u32, String>,
    #[cfg(exact_dynamic_colours)] palette: Option<&crate::dynamic_colours::DynamicPalette>,
) -> ChromeItemWire {
    let generation = snapshot.item(node_id).map_or(0, |it| it.node.generation);
    let parent_id = snapshot.parent(node_id).unwrap_or(0);
    let group_id = if parent_id != 0
        && snapshot
            .row::<Authored>(parent_id)
            .is_some_and(|(a, _)| a.role == Role::Group as u32)
    {
        parent_id
    } else {
        0
    };
    let prominent = snapshot
        .row::<ButtonFace>(node_id)
        .is_some_and(|(f, _)| matches!(f.style, 4 | 10 | 12));
    let has_popup = snapshot
        .row::<Authored>(node_id)
        .is_some_and(|(a, _)| (a.state & (exact_scene::state::EXPANDED | exact_scene::state::COLLAPSED)) != 0);
    let tint = resolve_item_tint(
        snapshot,
        node_id,
        host_dark,
        ignore_colour_scope,
        #[cfg(exact_dynamic_colours)]
        palette,
    );
    #[allow(unused_mut)]
    let mut icon_vec = find_symbol_vec_in_subtree(snapshot, node_id, spec_symbol);
    #[allow(unused_mut)]
    let mut title = if !spec_title.is_empty() {
        spec_title.to_owned()
    } else if icon_vec.is_empty() {
        find_text_in_subtree(snapshot, node_id)
    } else {
        String::new()
    };
    let original_title = title.clone();
    if is_back && icon_vec.is_empty() {
        let synthesized = if title.is_empty() || title.eq_ignore_ascii_case("back") {
            Some("back")
        } else if title.eq_ignore_ascii_case("close") {
            Some("close")
        } else {
            None
        };
        if let Some(sym) = synthesized {
            #[cfg(exact_canvas_images)]
            {
                icon_vec = crate::symbols::encode_symbol(sym).unwrap_or_default();
                if !icon_vec.is_empty() {
                    title.clear();
                }
            }
            #[cfg(not(exact_canvas_images))]
            let _ = sym;
        }
    }
    let label = if !spec_label.is_empty() {
        spec_label.to_owned()
    } else if let Some((_, ax_label)) = snapshot
        .row::<Authored>(node_id)
        .filter(|(_, s)| !s.is_empty())
    {
        ax_label.clone()
    } else if !original_title.is_empty() {
        original_title
    } else if is_back {
        "Back".to_owned()
    } else {
        String::new()
    };
    let mut flags = 0u8;
    if disabled {
        flags |= ITEM_FLAG_DISABLED;
    }
    if prominent {
        flags |= ITEM_FLAG_PROMINENT;
    }
    if is_back {
        flags |= ITEM_FLAG_IS_BACK;
    }
    if tint.is_some() {
        flags |= ITEM_FLAG_HAS_TINT;
    }
    if has_popup {
        flags |= ITEM_FLAG_HAS_POPUP;
    }
    ChromeItemWire {
        node_id,
        generation,
        group_id,
        flags,
        tint_argb: tint.unwrap_or(0),
        title,
        icon_vec,
        label,
        test_id: test_ids.get(&node_id).cloned().unwrap_or_default(),
    }
}

const BAR_HIDDEN: u32 = 2;
#[cfg(any(exact_canvas_images, exact_dynamic_colours))]
const _: () = assert!(BAR_HIDDEN == exact_schema::bars::Bar::Hidden as u32);

pub fn extract_chrome_bars(
    snapshot: &Snapshot,
    entries: &[EntryDeltaRow],
    host_dark: bool,
    ignore_colour_scope: bool,
    test_ids: &HashMap<u32, String>,
    #[cfg(exact_dynamic_colours)] palette: Option<&crate::dynamic_colours::DynamicPalette>,
) -> Vec<ChromeBarWire> {
    let chrome_rows = snapshot.rows::<Chrome>();
    if chrome_rows.is_empty() {
        return Vec::new();
    }
    let mut min_order_by_outlet: BTreeMap<u32, u32> = BTreeMap::new();
    for entry in entries {
        if entry.selected && !entry.is_placeholder() && entry.modal_group == 0 {
            min_order_by_outlet
                .entry(entry.outlet)
                .and_modify(|m| *m = (*m).min(entry.order))
                .or_insert(entry.order);
        }
    }
    let mut items_by_route: BTreeMap<u32, (Vec<(u32, u32, u32, &str)>, Vec<(u32, u32, u32, &str)>)> =
        BTreeMap::new();
    for (&item_key, (item, spec)) in snapshot.rows::<ChromeItem>() {
        // Skip search/readout-only items (bit 5 = readout, search has header == item.header & flags bit 2..4).
        if (item.flags & (1 << 5)) != 0 {
            continue;
        }
        let trailing = (item.flags & 1) != 0;
        let entry = items_by_route.entry(item.route).or_default();
        if trailing {
            entry.1.push((item.ordinal, item_key as u32, item.flags, spec.as_str()));
        } else {
            entry.0.push((item.ordinal, item_key as u32, item.flags, spec.as_str()));
        }
    }

    let mut out = Vec::with_capacity(chrome_rows.len());
    for (chrome, title) in chrome_rows.values() {
        if chrome.bar == BAR_HIDDEN {
            continue;
        }
        let entry = entries.iter().find(|e| e.node_id == chrome.node);
        let pushed = entry.is_some_and(|e| {
            e.selected
                && !e.is_placeholder()
                && e.presentation == 0
                && e.modal_group == 0
                && (e.is_back_top
                    || min_order_by_outlet
                        .get(&e.outlet)
                        .is_some_and(|&min_order| e.order > min_order))
        });
        let modal_backable = entry.is_some_and(|e| {
            e.selected
                && !e.is_placeholder()
                && (e.presentation != 0 || e.modal_group != 0)
                && e.is_back_top
        });
        let (mut leading_raw, mut trailing_raw) = items_by_route
            .remove(&chrome.node)
            .unwrap_or_default();
        leading_raw.sort_by_key(|r| (r.0, r.1));
        trailing_raw.sort_by_key(|r| (r.0, r.1));

        let mut leading = Vec::with_capacity(leading_raw.len() + 1);
        let mut has_back_in_leading = false;
        for (_, item_id, item_flags, spec) in leading_raw {
            let (st, ss, sl) = decode_chrome_spec(spec);
            let is_back = chrome.back != 0 && item_id == chrome.back;
            has_back_in_leading |= is_back;
            leading.push(build_item_wire(
                snapshot,
                item_id,
                st,
                ss,
                sl,
                (item_flags & (1 << 1)) != 0,
                is_back,
                host_dark,
                ignore_colour_scope,
                test_ids,
                #[cfg(exact_dynamic_colours)]
                palette,
            ));
        }
        if chrome.back != 0 && !has_back_in_leading {
            let disabled = snapshot
                .item(chrome.back)
                .is_some_and(|it| (it.node.flags & exact_scene::flag::DISABLED) != 0);
            leading.insert(
                0,
                build_item_wire(
                    snapshot,
                    chrome.back,
                    "",
                    "",
                    "",
                    disabled,
                    true,
                    host_dark,
                    ignore_colour_scope,
                    test_ids,
                    #[cfg(exact_dynamic_colours)]
                    palette,
                ),
            );
        } else if chrome.back == 0 && leading.is_empty() && (pushed || modal_backable) {
            let back_label = if modal_backable && !pushed { "Close" } else { "Back" };
            #[cfg(exact_canvas_images)]
            let back_vec = {
                let symbol_name = if modal_backable && !pushed { "close" } else { "back" };
                crate::symbols::encode_symbol(symbol_name).unwrap_or_default()
            };
            #[cfg(not(exact_canvas_images))]
            let back_vec = String::new();
            leading.push(ChromeItemWire {
                node_id: 0,
                generation: 0,
                group_id: 0,
                flags: ITEM_FLAG_IS_BACK,
                tint_argb: 0,
                title: String::new(),
                icon_vec: back_vec,
                label: back_label.to_owned(),
                test_id: String::new(),
            });
        }

        let mut trailing = Vec::with_capacity(trailing_raw.len());
        for (_, item_id, item_flags, spec) in trailing_raw {
            let (st, ss, sl) = decode_chrome_spec(spec);
            trailing.push(build_item_wire(
                snapshot,
                item_id,
                st,
                ss,
                sl,
                (item_flags & (1 << 1)) != 0,
                false,
                host_dark,
                ignore_colour_scope,
                test_ids,
                #[cfg(exact_dynamic_colours)]
                palette,
            ));
        }

        let subtitle = if chrome.subtitle != 0 {
            snapshot
                .row::<Text>(chrome.subtitle)
                .map(|(_, s)| s.trim().to_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let subtitle_test_id = if chrome.subtitle != 0 {
            test_ids.get(&chrome.subtitle).cloned().unwrap_or_default()
        } else {
            String::new()
        };
        let title_test_id = if chrome.header != 0 {
            find_heading_test_id(snapshot, chrome.header, test_ids)
        } else {
            String::new()
        };
        let back_generation = if chrome.back != 0 {
            snapshot.item(chrome.back).map_or(0, |it| it.node.generation)
        } else {
            0
        };
        let mut flags = ((chrome.title_align & 3) as u8) << 2;
        if chrome.large != 0 {
            flags |= BAR_FLAG_LARGE;
        }
        if pushed {
            flags |= BAR_FLAG_PUSHED;
        }
        out.push(ChromeBarWire {
            route_node_id: chrome.node,
            header_node_id: chrome.header,
            scroll_node_id: chrome.scroll,
            back_node_id: chrome.back,
            back_generation,
            bar_mode: u8::try_from(chrome.bar).unwrap_or(0),
            flags,
            title_weight: u16::try_from(chrome.title_weight).unwrap_or(0),
            title: title.clone(),
            title_test_id,
            subtitle,
            subtitle_test_id,
            leading,
            trailing,
        });
    }
    out
}

fn push_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn encode_item(buf: &mut Vec<u8>, item: &ChromeItemWire) {
    buf.extend_from_slice(&item.node_id.to_le_bytes());
    buf.extend_from_slice(&item.generation.to_le_bytes());
    buf.extend_from_slice(&item.group_id.to_le_bytes());
    buf.push(item.flags);
    buf.extend_from_slice(&item.tint_argb.to_le_bytes());
    push_str(buf, &item.title);
    push_str(buf, &item.icon_vec);
    push_str(buf, &item.label);
    push_str(buf, &item.test_id);
}

/// Append the optional compact `"CHRM"` tail block when `bars` is non-empty or clears previously
/// published bars (`P9`: writes 0 bytes when unused).
pub fn encode_chrome_tail(buf: &mut Vec<u8>, bars: &[ChromeBarWire], prev_had_bars: &mut bool) {
    if bars.is_empty() && !*prev_had_bars {
        return;
    }
    *prev_had_bars = !bars.is_empty();
    buf.extend_from_slice(&CHROME_TAIL_MAGIC.to_le_bytes());
    buf.extend_from_slice(&(bars.len() as u32).to_le_bytes());
    for bar in bars {
        buf.extend_from_slice(&bar.route_node_id.to_le_bytes());
        buf.extend_from_slice(&bar.header_node_id.to_le_bytes());
        buf.extend_from_slice(&bar.scroll_node_id.to_le_bytes());
        buf.extend_from_slice(&bar.back_node_id.to_le_bytes());
        buf.extend_from_slice(&bar.back_generation.to_le_bytes());
        buf.push(bar.bar_mode);
        buf.push(bar.flags);
        buf.extend_from_slice(&bar.title_weight.to_le_bytes());
        push_str(buf, &bar.title);
        push_str(buf, &bar.title_test_id);
        push_str(buf, &bar.subtitle);
        push_str(buf, &bar.subtitle_test_id);
        buf.extend_from_slice(&(bar.leading.len() as u16).to_le_bytes());
        for item in &bar.leading {
            encode_item(buf, item);
        }
        buf.extend_from_slice(&(bar.trailing.len() as u16).to_le_bytes());
        for item in &bar.trailing {
            encode_item(buf, item);
        }
    }
}
