out vec4 color;

const int DIRECTIONS = 8; // per side, so 64 in all
const int STEPS = 20;

void main() {
    vec2 uv = gl_FragCoord.xy / MULTIPLE_SIZE;
    float alt = unit_from_texel(uv.y, MULTIPLE_SIZE.y) * (u_top - u_radius);
    float mu_sun = unit_from_texel(uv.x, MULTIPLE_SIZE.x) * 2.0 - 1.0;
    // just off the floor, so rays going down hit it
    vec3 p = vec3(0.0, u_radius + max(alt, 1e-5 * u_radius), 0.0);
    vec3 sun = vec3(sqrt(max(1.0 - mu_sun * mu_sun, 0.0)), mu_sun, 0.0);

    vec3 twice = vec3(0.0); // sunlight that reaches here after exactly two scatters
    vec3 returned = vec3(0.0); // how much light from here scatters back to here
    for (int i = 0; i < DIRECTIONS; i++) {
        for (int j = 0; j < DIRECTIONS; j++) {
            // spread evenly over the sphere
            float cos_t = 1.0 - 2.0 * (float(i) + 0.5) / float(DIRECTIONS);
            float sin_t = sqrt(1.0 - cos_t * cos_t);
            float phi = 2.0 * PI * (float(j) + 0.5) / float(DIRECTIONS);
            vec3 dir = vec3(sin_t * cos(phi), cos_t, sin_t * sin(phi));

            float ground = ray_sphere(p, dir, u_radius).x;
            float end = ground > 0.0 ? ground : ray_sphere(p, dir, u_top).y;
            float low = clamp(-dot(p, dir), 0.0, end);
            vec3 trans = vec3(1.0);
            float t_prev = 0.0;
            for (int k = 0; k < STEPS; k++) {
                float t_next = bunched(float(k + 1) / float(STEPS), 0.0, low, end);
                float dt = t_next - t_prev;
                vec3 x = p + dir * (t_prev + 0.5 * dt);
                t_prev = t_next;

                vec3 rayleigh, haze, extinction;
                air_at(length(x) - u_radius, rayleigh, haze, extinction);
                vec3 step_trans = exp(-extinction * dt);
                vec3 scattered = trans * (rayleigh + haze) * (1.0 - step_trans) / max(extinction, vec3(1e-12));
                returned += scattered;
                twice += scattered * sun_transmittance(x, sun) / (4.0 * PI);
                trans *= step_trans;
            }

            // sunlight off the floor
            if (ground > 0.0) {
                vec3 hit = p + dir * ground;
                float lit = max(dot(normalize(hit), sun), 0.0);
                twice += trans * sun_transmittance(hit, sun) * lit * u_floor / PI;
            }
        }
    }
    float n = float(DIRECTIONS * DIRECTIONS);
    // each bounce past the second is `returned` times the one before
    color = vec4((twice / n) / max(1.0 - returned / n, vec3(0.01)), 1.0);
}
