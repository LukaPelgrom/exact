struct PostPayload { before: array<vec4f, 8>, now: array<vec4f, 8>, stepped: vec4u }
@group(1) @binding(0) var<storage, read> post_payloads: array<PostPayload>;
@group(2) @binding(0) var post_colour: texture_2d<f32>;
@group(2) @binding(1) var post_depth: texture_depth_2d;
struct PostVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) payload: u32,
}
@vertex fn post_vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> PostVertex {
    let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return PostVertex(vec4f(p[i], 1.0, 1.0), exact_record(instance).payload);
}
fn post_value(id: u32, stepped: u32, slot: u32) -> vec4f {
    let before = post_payloads[id].before[slot];
    let step = (stepped & (1u << slot)) != 0u;
    return select(mix(before, post_payloads[id].now[slot], exact_globals.phase), before, step && exact_globals.phase < 1.0);
}
fn post_srgb_to_linear(x: vec3f) -> vec3f {
    return select(x / 12.92, pow((x + vec3f(0.055)) / 1.055, vec3f(2.4)), x > vec3f(0.04045));
}
fn post_linear_to_srgb(x: vec3f) -> vec3f {
    return select(x * 12.92, 1.055 * pow(max(x, vec3f(0.0)), vec3f(1.0 / 2.4)) - vec3f(0.055), x > vec3f(0.0031308));
}
