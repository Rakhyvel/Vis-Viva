use std::collections::HashMap;

use hecs::{Entity, World};
use nalgebra_glm::DVec3;

use crate::{
    astro::{epoch::EphemerisTime, state::State},
    sim::{
        bodies::{Body, TileMap},
        docking::{dock_root, Docking},
        hierarchy::ParentBody,
        resources::power_factor,
    },
};

/// The type of instrument in a sensor
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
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

/// The total sample weight on each tile of a body, for each instrument
#[derive(Default)]
pub struct Observations(pub HashMap<Instrument, Vec<f64>>);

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
        let mut last_tile = None;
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
                        Some(hit) => {
                            // Most pixels see the same tile as the pixel before them, and that check is fast
                            let tile = last_tile
                                .filter(|&t| tiles.contains(t, hit))
                                .or_else(|| tiles.tile_at(hit));
                            last_tile = tile;
                            Pixel::Body(tile)
                        }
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

/// The body below the sensor `module` and the `n` by `n` pixels that it sees at `t`, or `None` if its craft is not in orbit
pub fn sensor_pixels(
    world: &World,
    module: Entity,
    t: EphemerisTime,
    n: usize,
) -> Option<(Entity, Vec<Pixel>)> {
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
    let pixels = sensor.look(pos, orbit_up(&state), body.body_radius, &tiles, n);
    Some((parent, pixels))
}

/// Adds the samples that each sensor that is on takes after `from` and until `to` to the observations of its body
pub fn take_samples(world: &World, from: EphemerisTime, to: EphemerisTime) {
    const SAMPLE_PIXELS: usize = 8;
    let secs = |t: EphemerisTime| (t - EphemerisTime::epoch()).as_secs();

    for (module, (sensor, docking)) in world.query::<(&Sensor, &Docking)>().iter() {
        if !sensor.enabled {
            continue;
        }
        // A sensor with only part of its power takes samples less frequently
        let cadence = sensor.cadence_s / power_factor(world, docking.host) as f64;
        let first = (secs(from) / cadence).floor() as i64 + 1;
        let last = (secs(to) / cadence).floor() as i64;
        for k in first..=last {
            let t = EphemerisTime::epoch() + EphemerisTime::from_secs(k as f64 * cadence);
            if let Some((body, pixels)) = sensor_pixels(world, module, t, SAMPLE_PIXELS) {
                observe(world, body, sensor.instrument, &pixels);
            }
        }
    }
}

/// Adds one sample to the observations of `body`, with each tile weighted by its part of the footprint
fn observe(world: &World, body: Entity, instrument: Instrument, pixels: &[Pixel]) {
    let seen: Vec<u32> = pixels
        .iter()
        .filter_map(|pixel| match pixel {
            Pixel::Body(Some(tile)) => Some(*tile),
            _ => None,
        })
        .collect();
    if seen.is_empty() {
        return;
    }

    let tile_count = world
        .get::<&TileMap>(body)
        .expect("every body has a TileMap")
        .tris
        .len();
    let mut observations = world
        .get::<&mut Observations>(body)
        .expect("every body has Observations");
    let weights = observations
        .0
        .entry(instrument)
        .or_insert_with(|| vec![0.0; tile_count]);
    for tile in &seen {
        weights[*tile as usize] += 1.0 / seen.len() as f64;
    }
}

/// How many tiles of `body` the `instrument` has seen, out of all of its tiles
pub fn tiles_seen(world: &World, body: Entity, instrument: Instrument) -> (usize, usize) {
    let total = world
        .get::<&TileMap>(body)
        .expect("every body has a TileMap")
        .tris
        .len();
    let seen = world
        .get::<&Observations>(body)
        .expect("every body has Observations")
        .0
        .get(&instrument)
        .map_or(0, |weights| weights.iter().filter(|&&w| w > 0.0).count());
    (seen, total)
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
    use crate::{
        render::icosphere::generate,
        sim::{bodies::Category, resources::test_world::host},
    };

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

    fn test_body() -> Body {
        Body {
            category: Category::Dwarf,
            body_radius: 1.0,
            rotation_period_hours: 24.0,
            rotation: 0.0,
            atmos_pressure: 0.0,
            temperature: 100.0,
            core_mass_fraction: 0.3,
            volatiles: 0.0,
            crustal_metals: 0.0,
            tidal_heating: 0.0,
            magnetic_field: false,
            density: 3.0,
            mu: 1.0,
        }
    }

    /// A craft at two radii above a 320 tile body, with a sensor that is on and uses `watts`
    fn orbiting(watts: f32) -> (World, Entity, Entity) {
        let (mut world, craft) = host();
        let body = world.spawn((
            test_body(),
            TileMap::new(generate(2).tile_tris),
            Observations::default(),
        ));
        let state = State {
            r: vec3(2.0, 0.0, 0.0),
            v: vec3(0.0, 0.5f64.sqrt(), 0.0),
            t: EphemerisTime::epoch(),
        };
        world
            .insert(craft, (ParentBody { id: body }, state))
            .unwrap();
        let docking = Docking {
            host: craft,
            host_port: 0,
            own_port: 0,
        };
        world.spawn((
            docking,
            Sensor {
                power_watts: watts,
                ..sensor(10.0)
            },
        ));
        (world, craft, body)
    }

    fn total_weight(world: &World, body: Entity) -> f64 {
        world
            .get::<&Observations>(body)
            .unwrap()
            .0
            .get(&Instrument::IrSpectrometer)
            .map_or(0.0, |weights| weights.iter().sum())
    }

    fn ten_cadences(world: &World) {
        let t0 = EphemerisTime::epoch();
        take_samples(world, t0, t0 + EphemerisTime::from_secs(600.0));
    }

    #[test]
    fn each_sample_spreads_one_unit_of_weight_over_the_tiles_it_sees() {
        let (world, _, body) = orbiting(0.0);
        ten_cadences(&world);
        assert!((total_weight(&world, body) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_half_powered_sensor_samples_half_as_often() {
        let (mut world, craft, body) = orbiting(100.0);
        panel(&mut world, craft, 50.0);
        ten_cadences(&world);
        assert!((total_weight(&world, body) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_sensor_that_is_off_samples_nothing() {
        let (mut world, _, body) = orbiting(0.0);
        for (_, sensor) in world.query_mut::<&mut Sensor>() {
            sensor.enabled = false;
        }
        ten_cadences(&world);
        assert_eq!(total_weight(&world, body), 0.0);
    }
}
