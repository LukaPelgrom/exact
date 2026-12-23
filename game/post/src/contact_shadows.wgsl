fn cs_eval(px: vec2i, full_size: vec2i, d0: f32, id: u32, jitter_px: vec2f) -> vec2f {
    if (d0 <= 1e-5) {
        return vec2f(0.0, 0.0);
    }
    let vp = exact_globals.view_proj;
    let m = transpose(vp);
    let cam = post_world_camera(m);
    let size = vec2f(full_size);
    let inv_size = vec2f(1.0) / max(size, vec2f(1.0));
    let uv0 = (vec2f(px) + 0.5) * inv_size;
    let pos = post_world_at(m, uv0, d0);
    let z_lin = post_linear_z(pos, d0, cam);

    let raw_sun = post_param(id, 0u).xyz;
    let max_distance = clamp(post_param(id, 1u).x, 0.01, 5.0);
    let thickness = clamp(post_param(id, 2u).x, 0.002, 1.0);
    let strength = clamp(post_param(id, 3u).x, 0.0, 1.0);
    let fade_start = max(post_param(id, 4u).x, 0.0);
    let fade_end = max(post_param(id, 5u).x, fade_start + 1e-3);
    let steps = clamp(i32(post_param(id, 6u).x), 4, 24);

    let sun_len2 = dot(raw_sun, raw_sun);
    if (strength <= 0.001 || sun_len2 < 1e-6) {
        return vec2f(0.0, z_lin);
    }
    let view_z0 = dot(pos - cam.ref_pt, cam.fwd);
    if ((cam.is_persp && view_z0 <= 0.0) || view_z0 >= fade_end) {
        return vec2f(0.0, z_lin);
    }
    let toward_sun = -raw_sun / sqrt(sun_len2);

    let limit = full_size - vec2i(1);
    let px_l = clamp(px - vec2i(1, 0), vec2i(0), limit);
    let px_r = clamp(px + vec2i(1, 0), vec2i(0), limit);
    let px_u = clamp(px - vec2i(0, 1), vec2i(0), limit);
    let px_d = clamp(px + vec2i(0, 1), vec2i(0), limit);
    let dl = textureLoad(post_depth, px_l, 0);
    let dr = textureLoad(post_depth, px_r, 0);
    let du = textureLoad(post_depth, px_u, 0);
    let dd = textureLoad(post_depth, px_d, 0);

    let pl = post_world_at(m, (vec2f(px_l) + 0.5) * inv_size, dl);
    let pr = post_world_at(m, (vec2f(px_r) + 0.5) * inv_size, dr);
    let pu = post_world_at(m, (vec2f(px_u) + 0.5) * inv_size, du);
    let pd = post_world_at(m, (vec2f(px_d) + 0.5) * inv_size, dd);

    let use_left = dl > 1e-5 && (dr <= 1e-5 || abs(d0 - dl) < abs(dr - d0));
    let use_up = du > 1e-5 && (dd <= 1e-5 || abs(d0 - du) < abs(dd - d0));
    let dpx = select(pr - pos, pos - pl, use_left);
    let dpy = select(pos - pd, pu - pos, use_up);
    let n_raw = cross(dpx, dpy);
    let n_len = length(n_raw);
    var n_geom = select(vec3f(0.0, 1.0, 0.0), n_raw / max(n_len, 1e-8), n_len > 1e-8);
    let view_vec = normalize(post_world_at(m, uv0, 1.0) - post_world_at(m, uv0, 0.5));
    if (dot(n_geom, view_vec) < 0.0) {
        n_geom = -n_geom;
    }

    let ndotl = dot(n_geom, toward_sun);
    if (ndotl <= 0.05) {
        return vec2f(0.0, z_lin);
    }

    let normal_bias = max(thickness * 0.15, 0.004);
    let origin = pos + n_geom * normal_bias;
    let start_jitter = 0.35 + 0.45 * post_ign(jitter_px);

    var occlusion = 0.0;
    for (var s = 0; s < steps; s++) {
        let frac = (f32(s) + start_jitter) / f32(steps);
        let ray_world = origin + toward_sun * (frac * max_distance);
        let clip = vp * vec4f(ray_world, 1.0);
        if (clip.w <= 1e-5) {
            break;
        }
        let ndc = clip.xyz / clip.w;
        let uv = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            break;
        }
        let spx = clamp(vec2i(floor(uv * size)), vec2i(0), limit);
        let sd = textureLoad(post_depth, spx, 0);
        if (sd <= 1e-5) {
            continue;
        }
        let ps = post_world_at(m, (vec2f(spx) + 0.5) * inv_size, sd);
        let delta = dot(ray_world - ps, cam.fwd);
        if (delta > 0.002 && delta < thickness) {
            let border = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
            let edge_fade = clamp(border / 0.04, 0.0, 1.0);
            let step_fade = 1.0 - frac * 0.35;
            let thick_fade = smoothstep(thickness, thickness * 0.7, delta);
            occlusion = max(occlusion, edge_fade * step_fade * thick_fade);
            break;
        }
    }

    let dist_t = clamp((view_z0 - fade_start) / max(fade_end - fade_start, 1e-4), 0.0, 1.0);
    let dist_fade = 1.0 - dist_t * dist_t * (3.0 - 2.0 * dist_t);
    let normal_weight = clamp(ndotl * 2.0, 0.0, 1.0);
    return vec2f(occlusion * dist_fade * normal_weight, z_lin);
}

@fragment fn cs_single(v: PostVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let px = clamp(vec2i(v.position.xy), vec2i(0), full_size - vec2i(1));
    let colour = textureLoad(post_colour, px, 0);
    let d0 = textureLoad(post_depth, px, 0);
    let strength = clamp(post_param(v.payload, 3u).x, 0.0, 1.0);
    let res = cs_eval(px, full_size, d0, v.payload, vec2f(px));
    return post_apply(colour, 1.0 - res.x * strength, v.payload);
}

@fragment fn cs_trace(v: PostVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let hpx = vec2i(v.position.xy);
    let px = clamp(hpx * 2 + vec2i(1), vec2i(0), full_size - vec2i(1));
    let d0 = textureLoad(post_depth, px, 0);
    let res = cs_eval(px, full_size, d0, v.payload, vec2f(hpx));
    return vec4f(res.x, floor(res.y), fract(res.y), 1.0);
}

@fragment fn cs_composite(v: PostVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let px = clamp(vec2i(v.position.xy), vec2i(0), full_size - vec2i(1));
    let colour = textureLoad(post_colour, px, 0);
    let strength = clamp(post_param(v.payload, 3u).x, 0.0, 1.0);
    let d0 = textureLoad(post_depth, px, 0);
    if (strength <= 0.001 || d0 <= 1e-5) {
        return post_apply(colour, 1.0, v.payload);
    }
    let m = transpose(exact_globals.view_proj);
    let cam = post_world_camera(m);
    let inv_size = vec2f(1.0) / max(vec2f(full_size), vec2f(1.0));
    let uv0 = (vec2f(px) + 0.5) * inv_size;
    let z_0 = post_linear_z(post_world_at(m, uv0, d0), d0, cam);
    let sigma = post_sigma(z_0, cam, 0.03);

    let half_size = vec2i(textureDimensions(post_extra_0));
    let h_limit = half_size - vec2i(1);
    let hf = (vec2f(px) - vec2f(1.0)) * 0.5;
    let hc = vec2i(floor(hf + vec2f(0.5)));

    var occ_sum = 0.0;
    var w_sum = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let g = hc + vec2i(dx, dy);
            let diff = vec2f(g) - hf;
            if (abs(diff.x) > 1.05 || abs(diff.y) > 1.05) {
                continue;
            }
            let sp = clamp(g, vec2i(0), h_limit);
            let s = textureLoad(post_extra_0, sp, 0);
            let z_s = s.g + s.b;
            let w = exp(-1.1 * dot(diff, diff)) * post_depth_weight(z_s, z_0, sigma);
            occ_sum += s.r * w;
            w_sum += w;
        }
    }
    let occ_final = select(0.0, occ_sum / w_sum, w_sum > 1e-4);
    return post_apply(colour, 1.0 - occ_final * strength, v.payload);
}
