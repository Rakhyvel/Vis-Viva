#version 330 core
const int MAX_STRIPES = 4; // keep in sync with MAX_STRIPES in geology.rs

uniform sampler2D u_stripes; // one column for each tile, one row for each stripe, the width in alpha
uniform float u_period;
uniform vec3 u_camera_pos;

in vec3 v_normal;
in vec3 v_world_pos;
in vec3 v_body_pos;
in vec2 v_uv;
out vec4 color;

// How much of the window from s - h to s + h is in the stripe from a to b, with the next and last repeats
float coverage(float s, float h, float a, float b) {
    float sum = 0.0;
    for (int shift = -1; shift <= 1; shift++) {
        float lo = max(a + float(shift), s - h);
        float hi = min(b + float(shift), s + h);
        sum += max(hi - lo, 0.0);
    }
    return sum;
}

void main() {
    int tile = int(v_uv.x * float(textureSize(u_stripes, 0).x));
    vec4 stripes[MAX_STRIPES];
    float total = 0.0;
    for (int k = 0; k < MAX_STRIPES; k++) {
        stripes[k] = texelFetch(u_stripes, ivec2(tile, k), 0);
        total += stripes[k].a;
    }
    // An unmapped tile shows the body below it
    if (total == 0.0) discard;

    // Average the stripes over the pixel, so that they become one color when they are too thin to see
    float t = dot(v_body_pos, normalize(vec3(1.0))) / u_period;
    float s = fract(t);
    float h = max(0.5 * fwidth(t), 1e-4);
    vec3 sum = vec3(0.0);
    float weight = 0.0;
    float start = 0.0;
    for (int k = 0; k < MAX_STRIPES; k++) {
        float end = start + stripes[k].a / total;
        float c = coverage(s, h, start, end);
        sum += stripes[k].rgb * c;
        weight += c;
        start = end;
    }

    // Light from the camera, so that the night side stays easy to read
    vec3 n = normalize(v_normal);
    float facing = max(dot(n, normalize(u_camera_pos - v_world_pos)), 0.0);
    color = vec4(sum / weight * (0.6 + 0.4 * facing), 0.8);
}
