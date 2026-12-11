use hecs::{Entity, World};
use nalgebra_glm::DVec3;

use crate::{
    astro::{epoch::EphemerisTime, state::State},
    sim::{
        bodies::{Body, TileMap},
        docking::{dock_root, Docking},
        hierarchy::ParentBody,
    },
};

/// The type of instrument in a sensor
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    IrSpectrometer,
}

impl Instrument {
    pub fn name(&self) -> &'static str {
        match self {
            Instrument::IrSpectrometer => "IR spectrometer",
        }
    }
}

/// What one pixel of a sensor sees
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pixel {
    /// Outside the round field of view
    Outside,
    Space,
    /// The parent body, at a tile if the body has tiles
    Body(Option<u32>),
}

/// A module that measures the body below its craft
pub struct Sensor {
    pub instrument: Instrument,
    pub enabled: bool,
    pub power_watts: f32,
    pub fov_deg: f64,
    pub cadence_s: f64,
}

impl Sensor {
    /// The `n` by `n` pixels that the sensor sees from `pos` above a body, with `up` at the top
    pub fn look(
        &self,
        pos: DVec3,
        up: DVec3,
        radius: f64,
        tiles: &TileMap,
        n: usize,
    ) -> Vec<Pixel> {
        let forward = -pos.normalize();
        let right = forward.cross(&up);
        let spread = (self.fov_deg / 2.0).to_radians().tan();

        let mut pixels = Vec::with_capacity(n * n);
        for row in 0..n {
            for col in 0..n {
                // From -1 to 1 across the field of view, with y up
                let x = (2 * col + 1) as f64 / n as f64 - 1.0;
                let y = 1.0 - (2 * row + 1) as f64 / n as f64;
                pixels.push(if x * x + y * y > 1.0 {
                    Pixel::Outside
                } else {
                    let dir = (forward + spread * (x * right + y * up)).normalize();
                    match first_hit(pos, dir, radius) {
                        Some(hit) => Pixel::Body(tiles.tile_at(hit)),
                        None => Pixel::Space,
                    }
                });
            }
        }
        pixels
    }
}

/// The direction at 90 degrees to the orbit plane of `state`, on the same side as the camera up
pub fn orbit_up(state: &State) -> DVec3 {
    let normal = state.r.cross(&state.v).normalize();
    if normal.z < 0.0 {
        -normal
    } else {
        normal
    }
}

/// The `n` by `n` pixels that the sensor `module` sees at `t`, or `None` if its craft is not in orbit
pub fn sensor_pixels(
    world: &World,
    module: Entity,
    t: EphemerisTime,
    n: usize,
) -> Option<Vec<Pixel>> {
    let sensor = world
        .get::<&Sensor>(module)
        .expect("sensor_pixels is only called on sensors");
    let craft = world
        .get::<&Docking>(module)
        .expect("modules are docked to a craft")
        .host;
    let root = dock_root(world, craft);
    let state = world.get::<&State>(root).ok()?;
    let parent = world
        .get::<&ParentBody>(root)
        .expect("crafts have a parent body")
        .id;
    let body = world.get::<&Body>(parent).expect("parents are bodies");
    let tiles = world
        .get::<&TileMap>(parent)
        .expect("every body has a TileMap");
    let pos = state.propagate(t, body.mu).ok()?.r;
    Some(sensor.look(pos, orbit_up(&state), body.body_radius, &tiles, n))
}

/// Where a ray from `origin` along `dir` first hits a sphere of `radius` at the coordinate origin
fn first_hit(origin: DVec3, dir: DVec3, radius: f64) -> Option<DVec3> {
    let b = origin.dot(&dir);
    let c = origin.norm_squared() - radius * radius;
    let discriminant = b * b - c;
    if discriminant < 0.0 {
        return None;
    }
    let t = -b - discriminant.sqrt();
    (t >= 0.0).then(|| origin + t * dir)
}

#[cfg(test)]
mod tests {
    use nalgebra_glm::vec3;

    use super::*;
    use crate::render::icosphere::generate;

    const N: usize = 16;

    fn sensor(fov_deg: f64) -> Sensor {
        Sensor {
            instrument: Instrument::IrSpectrometer,
            enabled: true,
            power_watts: 0.0,
            fov_deg,
            cadence_s: 60.0,
        }
    }

    #[test]
    fn from_far_away_the_body_is_a_disk_in_space() {
        let no_tiles = TileMap::new(vec![]);
        let view = sensor(10.0).look(vec3(16.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), 1.0, &no_tiles, N);
        assert_eq!(view[8 * N + 8], Pixel::Body(None));
        assert_eq!(view[8 * N], Pixel::Space);
        assert_eq!(view[0], Pixel::Outside);
    }

    #[test]
    fn the_top_of_the_view_is_the_up_side_of_the_body() {
        let tiles = TileMap::new(generate(2).tile_tris);
        let view = sensor(60.0).look(vec3(1.5, 0.0, 0.0), vec3(0.0, 0.0, 1.0), 1.0, &tiles, N);
        let latitude = |pixel: Pixel| match pixel {
            Pixel::Body(Some(tile)) => tiles.latitude(tile),
            other => panic!("expected a tile, got {other:?}"),
        };
        assert!(latitude(view[N / 2]) > 0.0);
        assert!(latitude(view[(N - 1) * N + N / 2]) < 0.0);
    }

    #[test]
    fn the_orbit_up_is_on_the_camera_side() {
        let state = State {
            r: vec3(1.0, 0.0, 0.0),
            v: vec3(0.0, -1.0, 0.0),
            t: EphemerisTime::epoch(),
        };
        assert_eq!(orbit_up(&state), vec3(0.0, 0.0, 1.0));
    }
}
