// High-quality sun shadow adapter for `Solids` (`LLP 1232.000 D5`).
// Delegates core RPDB + 12-tap IGN Vogel PCF + 10% cascade blend to
// `SHADOW_HIGH_CORE_WGSL` (`P11`).

fn lit_sun_matrix(i: u32) -> mat4x4f {
    return exact_globals.reads[i];
}

fn lit_sun_count() -> u32 {
    return LIT_CASCADES;
}

fn lit_sun_size() -> f32 {
    return f32(textureDimensions(lit_sun0).x);
}

fn lit_shadow_deriv(in: LitOut, front: bool, dw_dx: vec3f, dw_dy: vec3f) -> f32 {
    if (lit_payloads[in.material].v[2].z != 0.0) {
        return 1.0;
    }
    let l = lit_payloads[LIT_LIGHTS].v;
    let radius = l[7].z;
    let blend_frac = l[7].w;
    // No pass writes a temporal phase: `reads` holds the matrices of the
    // textures the pass reads, and with three cascades `reads[3]` is a local
    // shadow tile's. The sampling pattern is spatial alone.
    let jitter_phase = 0.0;
    return lit_sunlit_high(
        in.world,
        lit_normal(in, front),
        l[0].xyz,
        dw_dx,
        dw_dy,
        in.position.xy,
        jitter_phase,
        radius,
        blend_frac,
    );
}

// Preserves the exact `lit_shadow(in, front)` signature expected by `panes.rs`
// while computing screen-space derivatives in uniform control flow before any branch.
fn lit_shadow(in: LitOut, front: bool) -> f32 {
    let dw_dx = dpdx(in.world);
    let dw_dy = dpdy(in.world);
    return lit_shadow_deriv(in, front, dw_dx, dw_dy);
}

@fragment
fn lit_opaque_sun(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let dw_dx = dpdx(in.world);
    let dw_dy = dpdy(in.world);
    return lit_shade(in, front, lit_shadow_deriv(in, front, dw_dx, dw_dy));
}

@fragment
fn lit_cutout_sun(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let dw_dx = dpdx(in.world);
    let dw_dy = dpdy(in.world);
    if (!lit_kept(in)) {
        discard;
    }
    return lit_shade(in, front, lit_shadow_deriv(in, front, dw_dx, dw_dy));
}
