struct PostWorldRay {
    // On the near plane, not at the camera.
    origin: vec3f,
    // One unit long, away from the camera.
    direction: vec3f,
    // From `origin` to the surface that wrote the depth; 1e9 in the sky.
    distance: f32,
}

// The ray through an effect's `point` to the surface at its `depth.x`.
fn post_world_ray(point: vec2f, depth: f32) -> PostWorldRay {
    let m = transpose(exact_globals.view_proj);
    let x = m[0] - (point.x * 2.0 - 1.0) * m[3];
    let y = m[1] - (1.0 - point.y * 2.0) * m[3];
    let origin = post_world_divide(post_world_meet(x, y, m[2] - m[3]), m[3]);
    // Both planes hold the ray. The X normal points right and the Y normal up,
    // so their product in this order points away from the camera.
    let direction = normalize(cross(y.xyz, x.xyz));
    var distance = 1e9;
    if (depth > 0.0) {
        // Z = depth * W along the ray, where Z = W on the near plane.
        distance = dot(m[2], vec4f(origin, 1.0)) * (1.0 - depth)
            / dot(depth * m[3].xyz - m[2].xyz, direction);
    }
    return PostWorldRay(origin, direction, distance);
}
