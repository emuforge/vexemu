#version 450

struct GpuSegment {
    // Integrator coordinates (x0, y0, x1, y1) in ±MAX_COORD (+X right, +Y up).
    vec4 coords;
    // x = normalized beam brightness (0..1), yzw unused.
    vec4 params;
};

layout(std430, set = 0, binding = 0) readonly buffer SegmentBuffer {
    GpuSegment segments[];
};

layout(push_constant) uniform BeamParams {
    vec2 resolution;
    float inv_max_coord;
    float line_radius;
} pc;

layout(location = 0) out vec2 v_pos;
layout(location = 1) flat out vec2 v_a;
layout(location = 2) flat out vec2 v_b;
layout(location = 3) flat out float v_bright;
layout(location = 4) flat out float v_radius;

void main() {
    GpuSegment seg = segments[gl_InstanceIndex];

    // Map hardware integrator coordinates (±MAX_COORD, +Y up) directly to arbitrary pixel space.
    vec2 half_res = pc.resolution * 0.5;
    vec2 a = vec2(
        half_res.x * (1.0 + seg.coords.x * pc.inv_max_coord),
        half_res.y * (1.0 - seg.coords.y * pc.inv_max_coord)
    );
    vec2 b = vec2(
        half_res.x * (1.0 + seg.coords.z * pc.inv_max_coord),
        half_res.y * (1.0 - seg.coords.w * pc.inv_max_coord)
    );

    vec2 delta = b - a;
    float len = length(delta);
    vec2 dir = (len > 1e-4) ? (delta / len) : vec2(1.0, 0.0);
    vec2 perp = vec2(-dir.y, dir.x);

    // Tight quad around the thin anti-aliased line segment (radius + 1.5 px AA margin).
    float pad = pc.line_radius + 1.5;

    const vec2 corners[6] = vec2[6](
        vec2(0.0, -1.0),
        vec2(1.0, -1.0),
        vec2(1.0,  1.0),
        vec2(0.0, -1.0),
        vec2(1.0,  1.0),
        vec2(0.0,  1.0)
    );
    vec2 c = corners[gl_VertexIndex];
    vec2 end_pt = mix(a, b, c.x);
    float end_sign = (c.x < 0.5) ? -1.0 : 1.0;
    vec2 px = end_pt + dir * (end_sign * pad) + perp * (c.y * pad);

    vec2 ndc = (px / pc.resolution) * 2.0 - 1.0;
    gl_Position = vec4(ndc, 0.0, 1.0);

    v_pos = px;
    v_a = a;
    v_b = b;
    v_bright = seg.params.x;
    v_radius = pc.line_radius;
}
