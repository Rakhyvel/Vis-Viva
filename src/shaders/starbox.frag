in float v_light;
out vec4 f_color;

void main() {
    // no alpha, so the light of the star adds to what is behind it
    f_color = vec4(tonemap(vec3(v_light)), 0.0);
}
