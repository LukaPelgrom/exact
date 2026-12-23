const AO_PI: f32 = 3.14159265;
const AO_HALF_PI: f32 = 1.57079633;

fn ao_eval(px: vec2i, full_size: vec2i, d0: f32, id: u32, jitter_px: vec2f) -> vec2f {
    if (d0 <= 1e-5) {
        return vec2f(1.0, 0.0);
    }
    let m = transpose(exact_globals.view_proj);
    let cam = post_world_camera(m);
    let size = vec2f(full_size);
    let inv_size = vec2f(1.0) / max(size, vec2f(1.0));
    let uv0 = (vec2f(px) + 0.5) * inv_size;
    let pos = post_world_at(m, uv0, d0);
    let z_lin = post_linear_z(pos, d0, cam);

    let intensity = clamp(post_param(id, 0u).x, 0.0, 2.0);
    let radius = max(post_param(id, 1u).x, 0.02);
    let bias = clamp(post_param(id, 2u).x, 0.0, 0.5);
    let taps = clamp(i32(post_param(id, 3u).x), 4, 16);
    if (intensity <= 0.001) {
        return vec2f(1.0, z_lin);
    }

    let limit = full_size - vec2i(1);
    let view_vec = normalize(post_world_at(m, uv0, 1.0) - post_world_at(m, uv0, 0.5));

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

    let use_r = dr > 1e-5 && (dl <= 1e-5 || abs(dr - d0) < abs(dl - d0));
    let use_d = dd > 1e-5 && (du <= 1e-5 || abs(dd - d0) < abs(du - d0));
    let dx = select(pos - pl, pr - pos, use_r);
    let dy = select(pos - pu, pd - pos, use_d);
    let raw_n = cross(dy, dx);
    if (dot(raw_n, raw_n) < 1e-12) {
        return vec2f(1.0, z_lin);
    }
    var n = normalize(raw_n);
    if (dot(n, view_vec) < 0.0) {
        n = -n;
    }

    let step_x = post_world_at(m, uv0 + vec2f(inv_size.x, 0.0), d0) - pos;
    let step_y = post_world_at(m, uv0 + vec2f(0.0, inv_size.y), d0) - pos;
    let lx = max(length(step_x), 1e-5);
    let ly = max(length(step_y), 1e-5);
    let meters_per_px = 0.5 * (lx + ly);
    let cam_right = step_x / lx;
    let cam_down = step_y / ly;
    let raw_screen_r = radius / meters_per_px;
    let px_fade = smoothstep(0.8, 2.8, raw_screen_r);
    if (px_fade <= 0.001) {
        return vec2f(1.0, z_lin);
    }
    let screen_r = clamp(raw_screen_r, 2.0, min(size.x, size.y) * 0.10);

    let slices = clamp(taps / 3, 2, 5);
    let noise = post_ign(jitter_px);
    var vis_sum = 0.0;

    for (var s = 0; s < slices; s++) {
        let phi = (noise + f32(s) / f32(slices)) * AO_PI;
        let ds = vec2f(cos(phi), sin(phi));
        let ts = normalize(cam_right * ds.x + cam_down * ds.y);
        let raw_b = cross(view_vec, ts);
        if (dot(raw_b, raw_b) <= 1e-12) {
            vis_sum += 1.0;
            continue;
        }
        let bs = normalize(raw_b);
        let us = cross(bs, view_vec);

        var c_neg = -1.0;
        var c_pos = -1.0;

        for (var side_i = 0; side_i < 2; side_i++) {
            let side = select(1.0, -1.0, side_i == 0);
            var c_best = -1.0;
            for (var k = 1; k <= 4; k++) {
                let tk_base = (f32(k) - 0.5) / 4.0;
                let tk = tk_base * tk_base;
                let r_px = max(screen_r * tk, 1.0);
                let spx = clamp(
                    vec2i(floor(vec2f(px) + 0.5 + ds * (side * r_px))),
                    vec2i(0),
                    limit,
                );
                let sd = textureLoad(post_depth, spx, 0);
                if (sd <= 1e-5) {
                    continue;
                }
                let ps = post_world_at(m, (vec2f(spx) + 0.5) * inv_size, sd);
                let delta = ps - pos;
                let dist = length(delta);
                if (dist > 1e-4) {
                    let h = dot(delta, view_vec) / dist - bias;
                    let w = clamp((2.0 * radius - dist) / radius, 0.0, 1.0);
                    c_best = max(c_best, mix(-1.0, h, w));
                }
            }
            if (side_i == 0) {
                c_neg = c_best;
            } else {
                c_pos = c_best;
            }
        }

        let np = n - bs * dot(n, bs);
        let n_len = length(np);
        if (n_len > 1e-5) {
            let nu = np / n_len;
            let gamma = acos(clamp(dot(nu, view_vec), -1.0, 1.0)) * select(1.0, -1.0, dot(nu, us) < 0.0);
            let h1 = clamp(-acos(clamp(c_neg, -1.0, 1.0)), gamma - AO_HALF_PI, gamma + AO_HALF_PI);
            let h2 = clamp(acos(clamp(c_pos, -1.0, 1.0)), gamma - AO_HALF_PI, gamma + AO_HALF_PI);
            let term1 = -cos(2.0 * h1 - gamma) + cos(gamma) + 2.0 * h1 * sin(gamma);
            let term2 = -cos(2.0 * h2 - gamma) + cos(gamma) + 2.0 * h2 * sin(gamma);
            vis_sum += 0.25 * n_len * (term1 + term2);
        } else {
            vis_sum += 1.0;
        }
    }

    let vis = clamp(vis_sum / f32(slices), 0.0, 1.0);
    let ao = clamp(mix(1.0, pow(vis, intensity), px_fade), 0.12, 1.0);
    return vec2f(ao, z_lin);
}

@fragment fn ao_single(v: PostVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let px = clamp(vec2i(v.position.xy), vec2i(0), full_size - vec2i(1));
    let colour = textureLoad(post_colour, px, 0);
    let d0 = textureLoad(post_depth, px, 0);
    let res = ao_eval(px, full_size, d0, v.payload, vec2f(px));
    return post_apply(colour, res.x, v.payload);
}

@fragment fn ao_trace(v: PostVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let hpx = vec2i(v.position.xy);
    let px = clamp(hpx * 2 + vec2i(1), vec2i(0), full_size - vec2i(1));
    let d0 = textureLoad(post_depth, px, 0);
    let res = ao_eval(px, full_size, d0, v.payload, vec2f(hpx));
    return vec4f(res.x, floor(res.y), fract(res.y), 1.0);
}

@fragment fn ao_blur_h(v: PostVertex) -> @location(0) vec4f {
    let half_size = vec2i(textureDimensions(post_colour));
    let limit = half_size - vec2i(1);
    let hpx = clamp(vec2i(v.position.xy), vec2i(0), limit);
    let centre = textureLoad(post_colour, hpx, 0);
    let z_0 = centre.g + centre.b;
    if (z_0 <= 0.0) {
        return vec4f(1.0, 0.0, 0.0, 1.0);
    }
    let cam = post_world_camera(transpose(exact_globals.view_proj));
    let sigma = post_sigma(z_0, cam, 0.04);
    var ao_sum = 0.0;
    var w_sum = 0.0;
    for (var dx = -2; dx <= 2; dx++) {
        let sp = clamp(hpx + vec2i(dx, 0), vec2i(0), limit);
        let s = textureLoad(post_colour, sp, 0);
        let z_s = s.g + s.b;
        let a = abs(dx);
        let kw = select(select(0.12, 0.21, a == 1), 0.34, a == 0);
        let w = kw * post_depth_weight(z_s, z_0, sigma);
        ao_sum += s.r * w;
        w_sum += w;
    }
    let ao_h = select(centre.r, ao_sum / w_sum, w_sum > 1e-5);
    return vec4f(ao_h, centre.g, centre.b, 1.0);
}

@fragment fn ao_composite(v: PostVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let px = clamp(vec2i(v.position.xy), vec2i(0), full_size - vec2i(1));
    let colour = textureLoad(post_colour, px, 0);
    let intensity = clamp(post_param(v.payload, 0u).x, 0.0, 2.0);
    let d0 = textureLoad(post_depth, px, 0);
    if (intensity <= 0.001 || d0 <= 1e-5) {
        return post_apply(colour, 1.0, v.payload);
    }
    let m = transpose(exact_globals.view_proj);
    let cam = post_world_camera(m);
    let inv_size = vec2f(1.0) / max(vec2f(full_size), vec2f(1.0));
    let uv0 = (vec2f(px) + 0.5) * inv_size;
    let z_0 = post_linear_z(post_world_at(m, uv0, d0), d0, cam);
    let sigma = post_sigma(z_0, cam, 0.04);

    let half_size = vec2i(textureDimensions(post_extra_0));
    let h_limit = half_size - vec2i(1);
    let hf = (vec2f(px) - vec2f(1.0)) * 0.5;
    let h0 = vec2i(floor(hf));
    let fx = clamp(hf.x - f32(h0.x), 0.0, 1.0);

    var ao_sum = 0.0;
    var w_sum = 0.0;
    for (var ox = 0; ox <= 1; ox++) {
        let wx = select(1.0 - fx, fx, ox == 1);
        let hx = clamp(h0.x + ox, 0, h_limit.x);
        for (var oy = -2; oy <= 3; oy++) {
            let gy = h0.y + oy;
            let hy = clamp(gy, 0, h_limit.y);
            let dist_y = f32(gy) - hf.y;
            let s = textureLoad(post_extra_0, vec2i(hx, hy), 0);
            let z_s = s.g + s.b;
            let w = wx * exp(-0.35 * dist_y * dist_y) * post_depth_weight(z_s, z_0, sigma);
            ao_sum += s.r * w;
            w_sum += w;
        }
    }
    let ao_final = select(1.0, ao_sum / w_sum, w_sum > 1e-4);
    return post_apply(colour, ao_final, v.payload);
}
