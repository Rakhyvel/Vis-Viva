#version 330 core
uniform sampler2D u_texture; // one texel for each tile, the color in rgb and the single scattering albedo in alpha
uniform vec3 u_sun_dir;
uniform vec3 u_camera_pos;
uniform float u_asymmetry;
uniform float u_surge;
uniform float u_surge_width;

in vec3 v_normal;
in vec3 v_world_pos;
in vec2 v_uv;
out vec4 color;

// How bright the sunlit side shows on screen
const float EXPOSURE = 2.5;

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

// Takes linear light to the screen, and rolls off the brightest parts
vec3 tonemap(vec3 c) {
    c *= EXPOSURE;
    c = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), 0.0, 1.0);
    c = pow(c, vec3(1.0 / 2.2));
    // Dither to hide the bands in smooth dark gradients
    float n = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
    return c + (n - 0.5) / 255.0;
}

void main() {
    int tile = int(v_uv.x * float(textureSize(u_texture, 0).x));
    vec4 texel = texelFetch(u_texture, ivec2(tile, 0), 0);
    float w = texel.a;

    vec3 n = normalize(v_normal);
    vec3 l = normalize(u_sun_dir);
    vec3 v = normalize(u_camera_pos - v_world_pos);
    float cos_g = clamp(dot(l, v), -1.0, 1.0);

    // The color of a tile is how it looks from straight above with the sun right behind the camera
    float shade = radiance_factor(w, dot(n, l), dot(n, v), cos_g) / radiance_factor(w, 1.0, 1.0, 1.0);
    vec3 albedo = pow(texel.rgb, vec3(2.2));
    color = vec4(tonemap(albedo * shade), 1.0);
}
