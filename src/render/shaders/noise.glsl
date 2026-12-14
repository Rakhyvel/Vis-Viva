// A random number from 0 to 1 for each whole-number point in space
float hash3(vec3 p) {
    uvec3 q = uvec3(ivec3(floor(p)));
    uint h = q.x * 0x8DA6B343u ^ q.y * 0xD8163841u ^ q.z * 0xCB1AB31Fu;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    h ^= h >> 16;
    return float(h) * (1.0 / 4294967295.0);
}

// Smooth noise from 0 to 1, blended between random values at the corners of each whole-number cube
float value_noise(vec3 p) {
    vec3 i = floor(p);
    vec3 f = fract(p);
    vec3 u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(mix(hash3(i), hash3(i + vec3(1.0, 0.0, 0.0)), u.x),
            mix(hash3(i + vec3(0.0, 1.0, 0.0)), hash3(i + vec3(1.0, 1.0, 0.0)), u.x), u.y),
        mix(mix(hash3(i + vec3(0.0, 0.0, 1.0)), hash3(i + vec3(1.0, 0.0, 1.0)), u.x),
            mix(hash3(i + vec3(0.0, 1.0, 1.0)), hash3(i + vec3(1.0, 1.0, 1.0)), u.x), u.y),
        u.z);
}

// Noise from 0 to 1 with detail at every size
float fbm(vec3 p) {
    float sum = 0.0;
    float amp = 0.5;
    for (int i = 0; i < 5; i++) {
        sum += amp * value_noise(p);
        p = p * 2.03 + 17.0;
        amp *= 0.5;
    }
    return sum / 0.96875; // the amps add up to this
}
