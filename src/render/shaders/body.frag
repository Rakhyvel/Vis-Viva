uniform sampler2D u_texture; // one texel for each tile, the color in rgb and the single scattering albedo in alpha
uniform vec3 u_camera_pos;
uniform vec3 u_center; // the middle of the body
uniform vec3 u_sun; // toward the sun, from the body
uniform bool u_has_air;
uniform float u_asymmetry;
uniform float u_surge;
uniform float u_surge_width;

in vec3 v_normal;
in vec3 v_world_pos;
in vec2 v_uv;
out vec4 color;

const int STEPS = 16;

// How bright a spot looks as a part of a perfect white sheet that faces the sun, the same as radiance_factor in photometry.rs
float radiance_factor(float w, float mu0, float mu, float cos_g) {
    if (mu0 <= 0.0 || mu <= 0.0) return 0.0;
    float spread = 1.0 + 2.0 * u_asymmetry * cos_g + u_asymmetry * u_asymmetry;
    float single = (1.0 - u_asymmetry * u_asymmetry) / (spread * sqrt(spread));
    float half_tan = sqrt((1.0 - cos_g) / max(1.0 + cos_g, 1e-6));
    float surge = u_surge / (1.0 + half_tan / u_surge_width);
    float gamma = sqrt(1.0 - w);
    float h0 = (1.0 + 2.0 * mu0) / (1.0 + 2.0 * gamma * mu0);
    float h = (1.0 + 2.0 * mu) / (1.0 + 2.0 * gamma * mu);
    return w / 4.0 * mu0 / (mu0 + mu) * ((1.0 + surge) * single + h0 * h - 1.0);
}

void main() {
    int tile = int(v_uv.x * float(textureSize(u_texture, 0).x));
    vec4 texel = texelFetch(u_texture, ivec2(tile, 0), 0);
    float w = texel.a;

    vec3 n = normalize(v_normal);
    vec3 v = normalize(u_camera_pos - v_world_pos);
    float cos_g = clamp(dot(u_sun, v), -1.0, 1.0);

    // The color of a tile is how it looks from straight above with the sun right behind the camera
    float shade = radiance_factor(w, dot(n, u_sun), dot(n, v), cos_g) / radiance_factor(w, 1.0, 1.0, 1.0);
    vec3 albedo = pow(texel.rgb, vec3(2.2));
    if (!u_has_air) {
        color = vec4(tonemap(albedo * shade), 1.0);
        return;
    }

    // Sunlight reaches the ground through the air, and the rest of the sky lights it too
    vec3 p = v_world_pos - u_center;
    vec3 sun_t = sun_transmittance(p, u_sun);
    vec3 sky = sky_light(p, u_sun);
    vec3 ground = albedo * (shade * sun_t + sky);

    // patchy clouds hide some of the ground, lit like a deck
    float lit = max(dot(normalize(p), u_sun), 0.0);
    vec3 clouds = u_cloud * (lit * sun_t + sky);
    vec3 below = mix(ground, clouds, cloudiness(p));

    // The light off the ground comes back up through the air, which follows the tiles all the way down
    vec3 ro = u_camera_pos - u_center;
    float start = max(ray_sphere(ro, -v, u_top).x, 0.0);
    float end = length(v_world_pos - u_camera_pos);
    vec3 trans;
    vec3 light = PI * scatter(ro, -v, start, end, u_sun, STEPS, trans);
    color = vec4(tonemap(light + trans * below), 1.0);
}
