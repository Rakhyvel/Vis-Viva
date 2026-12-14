out vec4 color;

const int STEPS = 40;

void main() {
    float r, mu;
    transmittance_ray(gl_FragCoord.xy / TRANSMITTANCE_SIZE, r, mu);
    float end = distance_to_top(r, mu);
    float low = clamp(-r * mu, 0.0, end);
    vec3 depth = vec3(0.0);
    float t_prev = 0.0;
    for (int i = 0; i < STEPS; i++) {
        float t_next = bunched(float(i + 1) / float(STEPS), 0.0, low, end);
        float t = 0.5 * (t_prev + t_next);
        vec3 rayleigh, haze, extinction;
        air_at(sqrt(r * r + t * t + 2.0 * r * mu * t) - u_radius, rayleigh, haze, extinction);
        depth += extinction * (t_next - t_prev);
        t_prev = t_next;
    }
    color = vec4(exp(-depth), 1.0);
}
