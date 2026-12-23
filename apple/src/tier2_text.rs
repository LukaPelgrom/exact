//! Session-local Apple Tier-2 text integration (`LLP 1186.003` D4, `P9`, `P12`).
//!
//! Compiled only when an Apple core product opts into `--features tier2-text` and
//! `--cfg exact_tier2_text`. Owns one `CoreTextShaper` and optional on-device stress
//! corpus per session inside `CoreEngine`'s opaque host handle so `GlyphTextView.swift`
//! draws with the exact `CTFont` that `exact-text` shaped with and zero process-wide
//! mutable state exists.
use alloc::{boxed::Box, rc::Rc};
use core::{cell::RefCell, ffi::c_void, ptr};
use exact_layout::{FontId, Shaper};
use exact_text_coretext::{CoreTextShaper, StackMember};

pub(crate) type SharedCoreTextShaper = Rc<RefCell<CoreTextShaper>>;

struct Tier2HostState {
    shaper: SharedCoreTextShaper,
    env_revision: core::cell::Cell<u64>,
    #[cfg(feature = "tier2-stress-lab")]
    stress: RefCell<Option<stress::StressCorpus>>,
    #[cfg(feature = "tier2-stress-lab")]
    wire_scratch: RefCell<alloc::vec::Vec<u8>>,
}

/// Register every custom font stack (`stack >= 8`) declared in `plan` onto `shaper.fonts`
/// so Tier-2 CoreText shaping resolves bundled and installed custom families (`LLP 1019`).
fn register_plan_stacks(shaper: &mut CoreTextShaper, plan: &exact_plan::Plan) {
    use exact_plan::StackMemberKind as K;
    use exact_text_coretext::BundledFaceSpec;
    for fam in &plan.families {
        if fam.faces.len == 0 {
            continue;
        }
        let alias = plan.str(fam.name);
        if alias.is_empty() {
            continue;
        }
        let mut specs = Vec::with_capacity(fam.faces.len as usize);
        for fid in fam.faces.iter() {
            let f = plan.face(fid);
            let src = plan.str(f.source);
            if !src.is_empty() {
                specs.push(BundledFaceSpec {
                    source: src.to_owned(),
                    weight: f.weight,
                    weight_max: f.weight_max.max(f.weight),
                    italic: f.italic,
                });
            }
        }
        if !specs.is_empty() {
            shaper
                .fonts
                .register_bundled_family(alias.to_owned(), specs);
        }
    }
    for (idx, stack) in plan.stacks.iter().enumerate().skip(8) {
        let mut members = Vec::with_capacity(stack.members.len as usize);
        for m_id in stack.members.iter() {
            let m = plan.stack_member(m_id);
            match m.kind {
                K::Family => {
                    if let Some(fid) = m.family {
                        let name = plan.str(plan.familie(fid).name);
                        if !name.is_empty() {
                            members.push(StackMember::Family(name.to_owned()));
                        }
                    }
                }
                K::UiSerif | K::Serif => members.push(StackMember::Generic(1)),
                K::UiMonospace | K::Monospace => members.push(StackMember::Generic(2)),
                K::UiRounded => members.push(StackMember::Generic(3)),
                _ => members.push(StackMember::Generic(0)),
            }
        }
        if !members.is_empty() {
            shaper.fonts.register_custom_stack(idx as u16, members);
        }
    }
}

/// Attach a fresh session-local `CoreTextShaper` to `engine` via late-bound shaper attachment
/// on product builds (`driver_*_tier2`, preserving per-plan `P9` solver selection) or via
/// `driver_all_with_inline` on dynamic hosts (`LLP 1236.000` D1, `P12`).
pub(crate) fn install(engine: &mut crate::CoreEngine, plan: &exact_plan::Plan) {
    let mut raw_shaper = CoreTextShaper::default();
    register_plan_stacks(&mut raw_shaper, plan);
    let shaper: SharedCoreTextShaper = Rc::new(RefCell::new(raw_shaper));
    let for_driver = shaper.clone();
    let label_breaks = cfg!(target_os = "ios").then_some(exact_schema::Hyphens::Auto as u16);
    let state = Tier2HostState {
        shaper,
        env_revision: core::cell::Cell::new(0),
        #[cfg(feature = "tier2-stress-lab")]
        stress: RefCell::new(None),
        #[cfg(feature = "tier2-stress-lab")]
        wire_scratch: RefCell::default(),
    };
    #[cfg(all(exact_core_product, not(exact_apple_world)))]
    engine.set_tier2_shaper_attach(
        Box::new(move || {
            let s: Rc<RefCell<dyn Shaper>> = for_driver.clone();
            Box::new(move |driver| {
                exact_core_layout::attach_shaper_with_label_breaks(driver, s, label_breaks)
            })
        }),
        Box::new(state),
    );
    #[cfg(any(not(exact_core_product), exact_apple_world))]
    engine.set_tier2_layout_factory(
        Box::new(move || {
            let s: Rc<RefCell<dyn Shaper>> = for_driver.clone();
            exact_core_layout::attach_shaper_with_label_breaks(
                exact_core_layout::driver_all_tier2(),
                s,
                label_breaks,
            )
            .expect("Tier-2 driver accepts shaper")
        }),
        Box::new(state),
    );
}

#[cfg(exact_host_appkit)]
pub mod appkit {
    use super::*;
    use std::sync::Arc;

    #[derive(Clone)]
    struct DrawFont(exact_text_coretext::ffi::CtFont);

    // SAFETY: CTFont objects permit concurrent use across threads. Only an
    // immutable retained font crosses the boundary. The shaper stays on its owner.
    unsafe impl Send for DrawFont {}
    unsafe impl Sync for DrawFont {}

    /// An AppKit publication can reuse all previous bindings until a new
    /// face or size occurs. The session catalogue assigns stable face indices.
    #[derive(Clone, Default)]
    pub struct DrawFonts(Arc<Vec<((u32, u32), DrawFont)>>);

    impl DrawFonts {
        pub fn project(&mut self, engine: &crate::CoreEngine, revision: &exact_scene::Revision) {
            let mut shaper = None;
            let mut last_hit = None;
            for row in &revision.glyph_lines {
                let start = row.wire_offset as usize;
                let bytes = &revision.utf8[start..start + row.wire_count as usize];
                let wire = core::str::from_utf8(bytes).expect("glyph wire is base64");
                if wire.is_empty() {
                    continue;
                }
                exact_scene::exgl::visit_run_fonts_base64(wire, |face_index, size_bits| {
                    let key = (face_index, size_bits);
                    if last_hit == Some(key) {
                        return;
                    }
                    if let Err(pos) = self.0.binary_search_by_key(&key, |&(k, _)| k) {
                        let shaper = shaper.get_or_insert_with(|| {
                            engine
                                .tier2_host_handle()
                                .and_then(|host| host.downcast_ref::<Tier2HostState>())
                                .expect("shaped text requires a session font catalogue")
                                .shaper
                                .borrow_mut()
                        });
                        let id = FontId(key.0).at_size(f32::from_bits(key.1));
                        let font = shaper.fonts.font(id).clone();
                        Arc::make_mut(&mut self.0).insert(pos, (key, DrawFont(font)));
                    }
                    last_hit = Some(key);
                })
                .expect("published glyph lines");
            }
        }

        /// Borrowed until the presenter releases the frame.
        #[inline]
        pub fn get(&self, face: u32, size: u32) -> *const c_void {
            let key = (face, size);
            let slice = self.0.as_slice();
            let index = if slice.len() <= 16 {
                slice.iter().position(|&(k, _)| k == key)
            } else {
                slice.binary_search_by_key(&key, |&(k, _)| k).ok()
            };
            index.map_or(ptr::null(), |i| {
                let (_, font) = &slice[i];
                // SAFETY: the frame owns the retained CTFont for the borrow.
                unsafe { font.0.as_ptr() }
            })
        }
    }
}

#[cfg(not(feature = "captured-archive"))]
type Tier2Session = crate::Session;
#[cfg(feature = "captured-archive")]
type Tier2Session = crate::captured_session::Session<crate::CoreEngine>;

unsafe fn session_state<'a>(raw: *mut c_void) -> Option<&'a Tier2HostState> {
    let handle = raw
        .cast::<Tier2Session>()
        .as_ref()?
        .engine_ref()?
        .engine
        .tier2_host_handle()?;
    handle.downcast_ref()
}

/// Borrow the live `CTFontRef` owned by this session's `CoreTextShaper` for `(face_index, size_bits)`.
///
/// # Safety
/// `raw` must be a live session handle created by this archive and accessed on the main thread.
/// The returned `CTFontRef` stays valid while the session lives.
#[no_mangle]
pub unsafe extern "C" fn exact_session_font_ref(
    raw: *mut c_void,
    face_index: u32,
    size_bits: u32,
) -> *const c_void {
    let Some(state) = session_state(raw) else {
        return ptr::null();
    };
    let mut shaper = state.shaper.borrow_mut();
    let id = FontId(face_index).at_size(f32::from_bits(size_bits));
    shaper.fonts.font(id).as_ptr()
}

/// Invalidate session-local Tier-2 shaping caches and bump the layout driver's
/// `EnvRevision` on host typography changes (Dynamic Type, Bold Text, locale,
/// or registered font changes; `LLP 1186.004` D3, `P12`).
///
/// # Safety
/// `raw` must be a live exclusive session handle accessed on the main thread.
#[no_mangle]
pub unsafe extern "C" fn exact_session_tier2_invalidate_env(raw: *mut c_void) -> u64 {
    let next = {
        let Some(state) = session_state(raw) else {
            return 0;
        };
        state.shaper.borrow_mut().reset_session_caches();
        let next = state.env_revision.get().wrapping_add(1);
        state.env_revision.set(next);
        next
    };
    if let Ok(session) = (*raw.cast::<Tier2Session>()).engine() {
        session.engine.set_layout_env_revision(next);
    }
    next
}

#[cfg(feature = "tier2-stress-lab")]
pub use stress::{
    exact_session_stress_prepare, exact_session_stress_reflow, exact_session_tier2_benchmark,
    exact_tier2_benchmark_into,
};

#[cfg(feature = "tier2-stress-lab")]
mod stress;
