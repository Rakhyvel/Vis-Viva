#version 330 core

in float v_brightness;
out vec4 f_color;

void main() {
    f_color = vec4(vec3(v_brightness), v_brightness);
}
