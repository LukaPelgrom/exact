let pat = (fx_packed >> 3u) & 15u;
let pat_scale = max(f32((fx_packed >> 7u) & 127u) * 0.125, 0.125);
let pat_strength = f32((fx_packed >> 14u) & 31u) / 31.0;

if (pat != 0u && pat_strength > 0.001) {
    let inv_s = 1.0 / pat_scale;
    FX_PATTERNS
}
