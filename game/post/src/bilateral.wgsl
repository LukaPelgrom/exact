struct PostCamera {
    ref_pt: vec3f,
    fwd: vec3f,
    span: f32,
    ortho_h: f32,
    is_persp: bool,
}

fn post_param(id: u32, slot: u32) -> vec4f {
    return post_value(id, post_payloads[id].stepped.x, slot);
}

fn post_apply(colour: vec4f, factor: f32, id: u32) -> vec4f {
    let flags = post_payloads[id].stepped;
    if (factor == 1.0 && flags.y == flags.z) {
        return colour;
    }
    var c = select(colour.rgb, post_srgb_to_linear(colour.rgb), flags.y != 0u);
    c *= factor;
    c = select(c, post_linear_to_srgb(c), flags.z != 0u);
    return vec4f(c, colour.a);
}

fn post_ign(px: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(px, vec2f(0.06711056, 0.00583715))));
}

fn post_world_camera(m: mat4x4f) -> PostCamera {
    let p_near = post_world_divide(post_world_meet(m[0], m[1], m[2] - m[3]), m[3]);
    let p_mid = post_world_divide(post_world_meet(m[0], m[1], m[2] - 0.5 * m[3]), m[3]);
    let fwd = normalize(p_mid - p_near);
    let eye_h = post_world_meet(m[0], m[1], m[3]);
    let is_persp = abs(eye_h.w) > 1e-6;
    let eye = eye_h.xyz / select(1.0, eye_h.w, is_persp);
    let ref_pt = select(p_mid, eye, is_persp);
    let span = 1.0 / max(length(m[2].xyz), 1e-6);
    let ortho_h = 2.0 / max(length(m[1].xyz), 1e-6);
    return PostCamera(ref_pt, fwd, span, ortho_h, is_persp);
}

fn post_linear_z(pos: vec3f, d_ndc: f32, cam: PostCamera) -> f32 {
    if (d_ndc <= 1e-5) {
        return 0.0;
    }
    if (cam.is_persp) {
        return clamp(dot(pos - cam.ref_pt, cam.fwd), 0.001, 65000.0);
    }
    return clamp((1.0 - d_ndc) * cam.span + 1.0, 1.0, 65000.0);
}

fn post_sigma(z: f32, cam: PostCamera, fraction: f32) -> f32 {
    return max(select(cam.ortho_h, z, cam.is_persp), 0.5) * fraction;
}

fn post_depth_weight(z_s: f32, z_0: f32, sigma: f32) -> f32 {
    if (z_s <= 0.0) {
        return 0.0;
    }
    return exp(-abs(z_s - z_0) / sigma);
}
