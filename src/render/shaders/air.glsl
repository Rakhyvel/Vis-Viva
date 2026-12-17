uniform float u_radius; // the ground or the cloud tops, in Earth radii
uniform float u_top; // the top of the air
uniform vec3 u_rayleigh; // per Earth radius, at the bottom
uniform vec3 u_absorption;
uniform float u_gas_height;
uniform vec3 u_haze_extinction;
uniform vec3 u_haze_albedo;
uniform vec3 u_haze_g;
uniform float u_haze_height;
uniform vec3 u_floor; // the albedo of what the air sits on
uniform sampler2D u_transmittance_lut;
uniform sampler2D u_multiple_lut;
uniform sampler2D u_sky_light_lut;
uniform bool u_faceted; // whether the ground is flat tiles rather than a ball
uniform mat3 u_turn; // turns a direction in the world into the body's own frame
uniform sampler2D u_ground_lut; // how far out the tiles are in each direction, as a share of u_radius

const float PI = 3.14159265;
const vec2 TRANSMITTANCE_SIZE = vec2(128.0, 64.0); // keep in sync with air.rs
const vec2 MULTIPLE_SIZE = vec2(32.0); // keep in sync with air.rs
const float SKY_LIGHT_SIZE = 32.0; // keep in sync with air.rs

// Near and far distances where the ray hits a ball of radius r at the origin, (-1, -1) on a miss
vec2 ray_sphere(vec3 ro, vec3 rd, float r) {
    float b = dot(ro, rd);
    float c = dot(ro, ro) - r * r;
    float d = b * b - c;
    if (d < 0.0) return vec2(-1.0);
    d = sqrt(d);
    return vec2(-b - d, -b + d);
}

// How high p is above the ground under it
float height(vec3 p) {
    float r = length(p);
    if (!u_faceted) return r - u_radius;
    vec3 d = u_turn * (p / r);
    vec2 uv = vec2(atan(d.y, d.x) / (2.0 * PI) + 0.5, asin(clamp(d.z, -1.0, 1.0)) / PI + 0.5);
    vec2 bytes = textureLod(u_ground_lut, uv, 0.0).rg;
    return r - u_radius * dot(bytes, vec2(65280.0, 255.0) / 65535.0);
}

// What the air at height h scatters by gas and by haze, and what it takes out of a beam, per Earth radius
void air_at(float h, out vec3 rayleigh, out vec3 haze, out vec3 extinction) {
    h = max(h, 0.0);
    float gas = exp(-h / u_gas_height);
    float dust = exp(-h / u_haze_height);
    rayleigh = u_rayleigh * gas;
    haze = u_haze_extinction * u_haze_albedo * dust;
    extinction = (u_rayleigh + u_absorption) * gas + u_haze_extinction * dust;
}

float phase_rayleigh(float mu) {
    return 3.0 / (16.0 * PI) * (1.0 + mu * mu);
}

// How much the haze scatters at an angle with cosine mu from the sun, Cornette and Shanks 1992
vec3 phase_haze(float mu) {
    vec3 g2 = u_haze_g * u_haze_g;
    return 3.0 / (8.0 * PI) * ((1.0 - g2) * (1.0 + mu * mu))
        / ((2.0 + g2) * pow(1.0 + g2 - 2.0 * u_haze_g * mu, vec3(1.5)));
}

// The distance at u from 0 to 1 along a ray from a to b, with the steps bunched up toward low where the air is thickest
float bunched(float u, float a, float low, float b) {
    float f = (low - a) / max(b - a, 1e-12);
    if (u <= f && f > 0.0) {
        float s = 1.0 - u / f;
        return low - (low - a) * s * s;
    }
    float s = (u - f) / max(1.0 - f, 1e-12);
    return low + (b - low) * s * s;
}

float distance_to_top(float r, float mu) {
    float d = r * r * (mu * mu - 1.0) + u_top * u_top;
    return max(-r * mu + sqrt(max(d, 0.0)), 0.0);
}

float texel_from_unit(float x, float size) {
    return 0.5 / size + x * (1.0 - 1.0 / size);
}

float unit_from_texel(float u, float size) {
    return (u - 0.5 / size) / (1.0 - 1.0 / size);
}

// Where the transmittance lookup keeps the ray from radius r going up at cosine mu, Bruneton 2017
vec2 transmittance_uv(float r, float mu) {
    float h = sqrt(u_top * u_top - u_radius * u_radius);
    float rho = sqrt(max(r * r - u_radius * u_radius, 0.0));
    float d = distance_to_top(r, mu);
    float d_min = u_top - r;
    float d_max = rho + h;
    return vec2(
        texel_from_unit((d - d_min) / (d_max - d_min), TRANSMITTANCE_SIZE.x),
        texel_from_unit(rho / h, TRANSMITTANCE_SIZE.y));
}

// The ray that the transmittance lookup keeps at uv, as its radius and the cosine of its angle up
void transmittance_ray(vec2 uv, out float r, out float mu) {
    float x_mu = unit_from_texel(uv.x, TRANSMITTANCE_SIZE.x);
    float x_r = unit_from_texel(uv.y, TRANSMITTANCE_SIZE.y);
    float h = sqrt(u_top * u_top - u_radius * u_radius);
    float rho = h * x_r;
    r = sqrt(rho * rho + u_radius * u_radius);
    float d_min = u_top - r;
    float d_max = rho + h;
    float d = d_min + x_mu * (d_max - d_min);
    mu = d == 0.0 ? 1.0 : clamp((h * h - rho * rho - d * d) / (2.0 * r * d), -1.0, 1.0);
}

// How much light gets from radius r out to space, going up at cosine mu
vec3 transmittance(float r, float mu) {
    r = clamp(r, u_radius, u_top);
    return textureLod(u_transmittance_lut, transmittance_uv(r, mu), 0.0).rgb;
}

// How much sunlight reaches p at height h, none when the body is in the way
vec3 sun_transmittance_at(vec3 p, float h, vec3 sun) {
    float r = u_radius + max(h, 0.0);
    float mu = dot(p, sun) / length(p);
    float horizon = -sqrt(max(1.0 - (u_radius / r) * (u_radius / r), 0.0));
    return mu < horizon ? vec3(0.0) : transmittance(r, mu);
}

vec3 sun_transmittance(vec3 p, vec3 sun) {
    return sun_transmittance_at(p, height(p), sun);
}

// Light at p, at height h, that bounced more than once, per unit of scattering and of sunlight, Hillaire 2020
vec3 multiple_scattering(vec3 p, float h, vec3 sun) {
    vec2 x = vec2(dot(p, sun) / length(p) * 0.5 + 0.5, clamp(h / (u_top - u_radius), 0.0, 1.0));
    vec2 uv = vec2(texel_from_unit(x.x, MULTIPLE_SIZE.x), texel_from_unit(x.y, MULTIPLE_SIZE.y));
    return textureLod(u_multiple_lut, uv, 0.0).rgb;
}

// Adds up the sunlight that the air scatters back along the ray between a and b, per unit of sunlight. trans is how much of what lies past b gets through
vec3 scatter(vec3 ro, vec3 rd, float a, float b, vec3 sun, int steps, out vec3 trans) {
    float low = clamp(-dot(ro, rd), a, b);
    float mu = dot(rd, sun);
    float phase_r = phase_rayleigh(mu);
    vec3 phase_h = phase_haze(mu);
    trans = vec3(1.0);
    vec3 light = vec3(0.0);
    float t_prev = a;
    for (int i = 0; i < steps; i++) {
        float t_next = bunched(float(i + 1) / float(steps), a, low, b);
        float dt = t_next - t_prev;
        vec3 p = ro + rd * (t_prev + 0.5 * dt);
        t_prev = t_next;

        float h = height(p);
        vec3 rayleigh, haze, extinction;
        air_at(h, rayleigh, haze, extinction);
        vec3 step_trans = exp(-extinction * dt);
        vec3 through = trans * (1.0 - step_trans) / max(extinction, vec3(1e-12));
        vec3 direct = (rayleigh * phase_r + haze * phase_h) * sun_transmittance_at(p, h, sun);
        light += (direct + (rayleigh + haze) * multiple_scattering(p, h, sun)) * through;
        trans *= step_trans;
    }
    return light;
}

// Light from the whole sky onto flat ground at p, per unit of sunlight
vec3 sky_light(vec3 p, vec3 sun) {
    float mu = dot(normalize(p), sun);
    vec2 uv = vec2(texel_from_unit(mu * 0.5 + 0.5, SKY_LIGHT_SIZE), 0.5);
    return textureLod(u_sky_light_lut, uv, 0.0).rgb;
}
