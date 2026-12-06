#version 330 core

layout(location = 0) in vec3 a_dir;
layout(location = 1) in float a_brightness;

uniform mat4 u_view_matrix;
uniform mat4 u_proj_matrix;

out float v_brightness;

void main() {
    v_brightness = a_brightness;
    // draw the stars infinitely far, all the way back on the far plane
    vec4 clip = u_proj_matrix * u_view_matrix * vec4(a_dir, 0.0);
    gl_Position = clip.xyww;
    gl_PointSize = a_brightness * 1.5;
}
