#version 330 core

layout(location = 0) in vec3 a_dir;
layout(location = 1) in float a_flux; // how much light the star sends, as a share of a star of magnitude 0

uniform mat4 u_view_matrix;
uniform mat4 u_proj_matrix;
uniform float u_star_scale; // the light of a star of magnitude 0 spread over one pixel, as a share of a white sunlit wall
uniform float u_exposure;

out float v_light;

void main() {
    // draw the stars infinitely far, all the way back on the far plane
    vec4 clip = u_proj_matrix * u_view_matrix * vec4(a_dir, 0.0);
    gl_Position = clip.xyww;
    // a star too bright for one pixel spreads its light over more of them, like glare in a lens
    float light = a_flux * u_star_scale;
    float size = clamp(sqrt(light * u_exposure), 1.0, 4.0);
    gl_PointSize = size;
    v_light = light / (size * size);
}
