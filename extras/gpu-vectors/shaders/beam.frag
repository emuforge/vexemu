#version 450

layout(location = 0) in vec2 v_pos;
layout(location = 1) flat in vec2 v_a;
layout(location = 2) flat in vec2 v_b;
layout(location = 3) flat in float v_bright;
layout(location = 4) flat in float v_radius;

layout(location = 0) out vec4 out_energy;

void main() {
    vec2 ab = v_b - v_a;
    float len2 = dot(ab, ab);
    float t = (len2 > 1e-6) ? clamp(dot(v_pos - v_a, ab) / len2, 0.0, 1.0) : 0.0;
    vec2 closest = v_a + ab * t;
    float d = length(v_pos - closest);

    // Crisp 1-pixel anti-aliased line coverage from (v_a) to (v_b), blended with MAX so corners
    // and overlapping strokes stay razor-sharp without blooming into blobs.
    float cov = 1.0 - smoothstep(max(v_radius - 0.35, 0.0), v_radius + 0.65, d);
    out_energy = vec4(v_bright * cov, 0.0, 0.0, 1.0);
}
