uniform vec3 u_camera_pos;
uniform vec3 u_center; // the middle of the body
uniform vec3 u_sun; // toward the sun, from the body
uniform bool u_opaque_floor; // whether the floor hides what is under it, so the shell draws it
uniform vec3 u_ground_albedo; // the average albedo of the bare ground

in vec3 v_world_pos;
out vec4 color;

const int STEPS = 24;

void main() {
    vec3 ro = u_camera_pos - u_center;
    vec3 rd = normalize(v_world_pos - u_camera_pos);
    float pixel = length(fwidth(rd));

    // reject non-far side
    bool far_side = !u_opaque_floor || length(ro) < u_top;
    if (gl_FrontFacing == far_side) discard;
    vec2 top = ray_sphere(ro, rd, u_top);
    if (top.y <= 0.0) discard;
    float start = max(top.x, 0.0);
    // only a body without tiles has a round floor, past the flat tiles of the others there is more air
    float floor_hit = ray_sphere(ro, rd, u_radius).x;
    bool hits_floor = u_opaque_floor && floor_hit > 0.0;
    float end = hits_floor ? floor_hit : top.y;

    // sunlight of pi makes a white sheet facing the sun come out at 1
    vec3 trans;
    vec3 light = PI * scatter(ro, rd, start, end, u_sun, STEPS, trans);
    if (hits_floor && u_opaque_floor) { // opaque
        vec3 p = ro + rd * end;
        vec3 n = normalize(p);
        float lit = max(dot(n, u_sun), 0.0);
        float footprint = pixel * end / u_radius / max(dot(n, -rd), 0.1);
        // give the decks some love
        light += trans * floor_color(p, u_ground_albedo, footprint) * (lit * sun_transmittance(p, u_sun) + sky_light(p, u_sun));
        color = vec4(tonemap(light), 1.0);
    } else {
        // premultiplied, so the air adds its light and lets through the rest
        color = vec4(tonemap(light), 1.0 - dot(trans, vec3(1.0 / 3.0)));
    }
}
