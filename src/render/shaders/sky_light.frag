out vec4 color;

const int DIRECTIONS = 8; // per side, so 64 over the sky
const int STEPS = 16;

void main() {
    float mu_sun = unit_from_texel(gl_FragCoord.x / SKY_LIGHT_SIZE, SKY_LIGHT_SIZE) * 2.0 - 1.0;
    vec3 p = vec3(0.0, u_radius * (1.0 + 1e-5), 0.0);
    vec3 sun = vec3(sqrt(max(1.0 - mu_sun * mu_sun, 0.0)), mu_sun, 0.0);

    vec3 light = vec3(0.0);
    for (int i = 0; i < DIRECTIONS; i++) {
        for (int j = 0; j < DIRECTIONS; j++) {
            // spread evenly over the sky, and tilted toward the ground by how steeply each comes down
            float cos_t = (float(i) + 0.5) / float(DIRECTIONS);
            float sin_t = sqrt(1.0 - cos_t * cos_t);
            float phi = 2.0 * PI * (float(j) + 0.5) / float(DIRECTIONS);
            vec3 dir = vec3(sin_t * cos(phi), cos_t, sin_t * sin(phi));
            vec3 trans;
            light += scatter(p, dir, 0.0, ray_sphere(p, dir, u_top).y, sun, STEPS, trans) * cos_t;
        }
    }
    // each direction holds an equal share of the half of the sphere above
    color = vec4(light * 2.0 * PI / float(DIRECTIONS * DIRECTIONS), 1.0);
}
