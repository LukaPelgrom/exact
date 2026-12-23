fn post_world_meet(a: vec4f, b: vec4f, c: vec4f) -> vec4f {
    return vec4f(
        dot(a.yzw, cross(b.yzw, c.yzw)),
        -dot(a.xzw, cross(b.xzw, c.xzw)),
        dot(a.xyw, cross(b.xyw, c.xyw)),
        -dot(a.xyz, cross(b.xyz, c.xyz)),
    );
}

// The guard is a distance of 1,000 km. W itself may be small, because it falls with
// the area of an orthographic view.
fn post_world_divide(p: vec4f, row: vec4f) -> vec3f {
    let q = select(p, -p, dot(row, p) < 0.0);
    return q.xyz / max(abs(q.w), 1e-6 * length(q.xyz)) * select(1.0, -1.0, q.w < 0.0);
}

fn post_world_at(m: mat4x4f, uv: vec2f, z: f32) -> vec3f {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = post_world_meet(m[0] - ndc.x * m[3], m[1] - ndc.y * m[3], m[2] - z * m[3]);
    return post_world_divide(p, m[3]);
}
