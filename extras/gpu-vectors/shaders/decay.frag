#version 450

layout(push_constant) uniform DecayParams {
    float persistence;
} pc;

layout(location = 0) out vec4 out_color;

void main() {
    // Multiplicative blend (src = DST_COLOR, dst = ZERO) scales existing phosphor energy in-place.
    out_color = vec4(pc.persistence, 0.0, 0.0, 1.0);
}
