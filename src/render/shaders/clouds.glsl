uniform vec3 u_cloud; // the color of the cloud tops
uniform float u_cover; // the share of the body that the clouds hide
uniform vec3 u_contrast; // how much brighter the zones and darker the belts of a giant are, as a share of the color of its cloud tops
uniform float u_bands; // how many bands lie between the poles of a giant
uniform float u_cells; // how many cells the air turns over in between the equator and a pole
uniform vec3 u_seed; // a different place in the noise for each body

const vec3 ROCK = vec3(0.15); // keep in sync with air.rs
const float STRETCH = 6.0;
const float DETAIL = 2.0;
const float PERSISTENCE = 0.6;
const int OCTAVES = 10;

float cloud_texture(vec3 d, float scale, float footprint) {
    float sum = 0.0;
    float amp = 0.5;
    float freq = scale;
    for (int i = 0; i < OCTAVES; i++) {
        // the jets shear big eddies into streaks, but small ones stay nearly round
        float stretch = mix(STRETCH, 1.0, float(i) / float(OCTAVES - 1));
        // detail smaller than a pixel turns into its average, so it does not shimmer
        float keep = 1.0 - smoothstep(0.25, 0.5, footprint * freq * stretch);
        if (keep <= 0.0) break;
        vec3 q = vec3(d.xy, d.z * stretch) * freq + u_seed + float(i) * 17.0;
        sum += amp * keep * (value_noise(q) - 0.5);
        freq *= 2.03;
        amp *= PERSISTENCE;
    }
    // the amps of every level add up to this
    return sum / (0.5 * (1.0 - pow(PERSISTENCE, float(OCTAVES))) / (1.0 - PERSISTENCE));
}

// How the bands of a giant tint its cloud tops at p, from about -1 in a dark belt to 1 in a bright zone
float band(vec3 p, float footprint) {
    vec3 d = u_turn * normalize(p);
    float lat = asin(clamp(d.z, -1.0, 1.0));
    float scale = 1.0 + 0.5 * u_bands;
    // the edges of the bands wave as the jets between them meander
    float edge = 0.4 * cloud_texture(d, scale, footprint);
    // a bright zone sits on the equator
    float x = lat / PI * u_bands + 0.5 + edge;
    // each band has its own strength, and eddies streak the inside of every one
    float strength = 0.5 + 0.5 * hash3(vec3(floor(x), u_seed.x, 7.0));
    float detail = DETAIL * cloud_texture(d, 4.0 * scale, footprint);
    // they give way to swirls near the poles
    float fade = 1.0 - smoothstep(1.0, 1.4, abs(lat));
    float s = sin(PI * x);
    return (sign(s) * sqrt(abs(s)) * strength + detail) * fade;
}

// How much cloud hides the ground at p, from 0 to 1
float cloudiness(vec3 p) {
    if (u_cover <= 0.0) return 0.0;
    vec3 d = u_turn * normalize(p);
    float lat = asin(clamp(d.z, -1.0, 1.0));
    // more cloud where the air of each cell rises, at the equator and where cells meet, and less where it sinks
    float cover = clamp(u_cover + 0.15 * cos(2.0 * u_cells * lat), 0.0, 1.0);
    // cloud where the noise rises above a level, set so that about `cover` of the body is cloudy
    float level = 0.5 + 0.3 * (0.5 - cover);
    return smoothstep(level - 0.04, level + 0.04, fbm(d * 5.0 + u_seed));
}

// The color of the floor at p, the banded cloud tops of a giant, or patchy clouds over `bare` ground, blurred past `footprint` radians
vec3 floor_color(vec3 p, vec3 bare, float footprint) {
    if (u_cover >= 1.0) return u_cloud * (1.0 + u_contrast * band(p, footprint));
    return mix(bare, u_cloud, cloudiness(p));
}
