use std::{
    collections::HashMap,
    f64::consts::PI,
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};

use hecs::{Entity, World};
use nalgebra_glm::DVec3;
use rand::{rngs::StdRng, Rng, SeedableRng};
use rand_distr::StandardNormal;

use crate::{
    astro::{epoch::EphemerisTime, state::State},
    sim::{
        atmosphere::Atmosphere,
        bodies::{Body, Category, TileMap},
        docking::{dock_root, Docking},
        geomes::{GeomeStack, TrueGeomes},
        hierarchy::ParentBody,
        magnetics::{crust_nanotesla, response, Magnetics},
        minerals::{Element, GeomeRecipe, Mineral},
        optics::AirColumn,
        photometry::{normal_albedo, radiance_factor, Geometry},
        resources::power_factor,
        world_position::WorldPosition,
    },
};

/// How far out from its middle a patch of crust that is all alike reaches (Connerney et al. 1999)
pub const PATCH_RADIUS_M: f64 = 1e5;
/// how high above the ground the global instruments read the crust
pub const READ_HEIGHT_M: f64 = 1e5;

/// The type of instrument in a sensor
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    IrSpectrometer,
    NeutronSpectrometer,
    IrRadiometer,
    GammaRaySpectrometer,
    Radar,
    Magnetometer,
    Gravimeter,
}

impl Instrument {
    pub const ALL: [Instrument; 7] = [
        Instrument::IrSpectrometer,
        Instrument::NeutronSpectrometer,
        Instrument::IrRadiometer,
        Instrument::GammaRaySpectrometer,
        Instrument::Radar,
        Instrument::Magnetometer,
        Instrument::Gravimeter,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Instrument::IrSpectrometer => "IR spectrometer",
            Instrument::NeutronSpectrometer => "Neutron spectrometer",
            Instrument::IrRadiometer => "IR radiometer",
            Instrument::GammaRaySpectrometer => "Gamma-ray spectrometer",
            Instrument::Radar => "Radar",
            Instrument::Magnetometer => "Magnetometer",
            Instrument::Gravimeter => "Gravimeter",
        }
    }

    /// Get how deep the instrument sees
    pub fn depth_m(&self) -> f64 {
        match self {
            Instrument::IrSpectrometer => 1e-5,
            Instrument::NeutronSpectrometer => 0.5,
            Instrument::IrRadiometer => 0.05,
            Instrument::GammaRaySpectrometer => 0.1,
            Instrument::Radar => 1.0,
            Instrument::Magnetometer => f64::INFINITY,
            Instrument::Gravimeter => f64::INFINITY,
        }
    }

    pub fn needs_sunlight(&self) -> bool {
        match self {
            Instrument::IrSpectrometer => true,

            Instrument::NeutronSpectrometer
            | Instrument::IrRadiometer
            | Instrument::Radar
            | Instrument::Magnetometer
            | Instrument::Gravimeter
            | Instrument::GammaRaySpectrometer => false,
        }
    }

    pub fn has_scope(&self) -> bool {
        true // keep just in case there's one that doesn't in the future
    }

    pub fn layer_signature(&self, layer: &GeomeRecipe) -> Vec<Band> {
        match self {
            Instrument::IrSpectrometer => ir_signature(layer),
            Instrument::NeutronSpectrometer => neutron_signature(layer),
            Instrument::IrRadiometer => radiometer_signature(layer),
            Instrument::GammaRaySpectrometer => gamma_signature(layer),
            Instrument::Radar => radar_signature(layer),
            Instrument::Magnetometer => unreachable!("reads the whole body"),
            Instrument::Gravimeter => unreachable!("reads the whole body"),
        }
    }

    pub fn reveals(&self) -> &'static [BodyProperty] {
        match self {
            Instrument::Magnetometer => &[BodyProperty::MagneticField],
            Instrument::Gravimeter => &[BodyProperty::CoreMass],

            Instrument::IrSpectrometer
            | Instrument::NeutronSpectrometer
            | Instrument::IrRadiometer
            | Instrument::Radar
            | Instrument::GammaRaySpectrometer => &[],
        }
    }

    pub fn through_air(&self, air: &AirColumn, airmass: f64) -> Vec<AirEffect> {
        match self {
            Instrument::IrSpectrometer => air
                .infrared
                .gas
                .iter()
                .zip(air.infrared.haze)
                .map(|(gas, haze)| {
                    // how much light off the ground that the haze lets through
                    let ground = (-haze * airmass).exp();
                    // how much light the gas leaves
                    let kept = (-gas * airmass).exp();
                    // the gas soaks up its own band
                    AirEffect {
                        offset: ground * (1.0 - kept),
                        gain: ground * kept,
                    }
                })
                .collect(),

            Instrument::NeutronSpectrometer => {
                // fast neutrons fade over about 140 g/cm^2 of air, as cosmic-ray neutrons do in the air of Earth (Desilets and Zreda 2003)
                const FADE_G_CM2: f64 = 140.0;
                vec![AirEffect {
                    offset: 0.0,
                    gain: (-air.mass_g_cm2 * airmass / FADE_G_CM2).exp(),
                }]
            }

            Instrument::IrRadiometer => {
                // a thick sky shows no day/night temp swings (like venus)
                const OPAQUE: f64 = 4.0;
                // the haze at 3 um, the band clsoest to the 10 um that warm ground glows at
                let gain = (-air.infrared.haze[2] * airmass).exp();
                vec![AirEffect {
                    offset: (1.0 - gain) * OPAQUE,
                    gain,
                }]
            }

            Instrument::GammaRaySpectrometer => {
                // air soaks up 0.052 cm^2/g of 1.5 MeV gamma rays (Hubbell and Seltzer 2004), so they fade over 19 g/cm^2
                const FADE_G_CM2: f64 = 19.0;
                let gain = (-air.mass_g_cm2 * airmass / FADE_G_CM2).exp();
                vec![AirEffect { offset: 0.0, gain }; 3]
            }

            // unbothered, in my lane
            Instrument::Radar | Instrument::Gravimeter => vec![AirEffect {
                offset: 0.0,
                gain: 1.0,
            }],

            // No band is affected by air
            Instrument::Magnetometer => vec![
                AirEffect {
                    offset: 0.0,
                    gain: 1.0,
                };
                3
            ],
        }
    }

    pub fn signature_on(&self, stack: &GeomeStack, magnetics: &Magnetics) -> Vec<Band> {
        match self {
            Instrument::Magnetometer => magnetometer_signature(stack, magnetics),
            _ => self.signature(stack),
        }
    }

    pub fn signature(&self, stack: &GeomeStack) -> Vec<Band> {
        SIGNATURES[*self as usize]
            .get(stack.index())
            .expect("SIGNATURES holds every instrument that reads the ground, and every stack")
            .clone()
    }

    fn work_out_signature(&self, stack: &GeomeStack) -> Vec<Band> {
        if *self == Instrument::Gravimeter {
            return gravimeter_signature(stack);
        }

        let mut bands: Vec<Band> = vec![];
        for (layer, weight) in stack.depth_weights(self.depth_m()) {
            if weight == 0.0 {
                continue; // too deep to send any signal back
            }

            let layer_bands = self.layer_signature(&layer);
            bands.resize(
                layer_bands.len(),
                Band {
                    mean: 0.0,
                    sigma: 0.0,
                },
            );
            for (band, layer_band) in bands.iter_mut().zip(layer_bands) {
                band.mean += weight * layer_band.mean;
                band.sigma += weight * layer_band.sigma;
            }
        }
        bands
    }

    /// Get the stddev of the noise in each band of a full sample
    pub fn noise(&self) -> f64 {
        match self {
            Instrument::IrSpectrometer => 0.01,
            Instrument::NeutronSpectrometer => 0.02,
            Instrument::IrRadiometer => 0.03,
            Instrument::GammaRaySpectrometer => 1.0,
            Instrument::Radar => 0.01,
            Instrument::Magnetometer => 5.0, // noisy!
            Instrument::Gravimeter => 2.0,   // noisy!
        }
    }
}

/// All the bands that each instrument reads from each stack
static SIGNATURES: LazyLock<Vec<Vec<Vec<Band>>>> = LazyLock::new(|| {
    Instrument::ALL
        .iter()
        .map(|&instrument| match instrument {
            // what it reads depends on the field around the body, so `signature_on` works it out each time
            Instrument::Magnetometer => vec![],
            _ => GeomeStack::all()
                .iter()
                .map(|stack| instrument.work_out_signature(stack))
                .collect(),
        })
        .collect()
});

/// what the air does to one band of a reading
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirEffect {
    /// what the air adds to the reading
    pub offset: f64,
    /// how much of the reading of the ground comes through the air
    pub gain: f64,
}

/// Holds the expected value of one band for a geome, and how much tiles differ from it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub mean: f64,
    pub sigma: f64,
}

/// What one pixel of a sensor sees
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pixel {
    /// Outside the round field of view
    Outside,
    Space,
    /// The parent body, at a tile if the body has tiles
    Body {
        tile: Option<u32>,
        geometry: Geometry,
    },
}

/// Holds what an instrument has measured on one tile
#[derive(Debug, Clone, Default)]
pub struct TileObservation {
    pub mean: Vec<f64>,
    pub weight: f64,
    pub airmass: f64,
}

impl TileObservation {
    /// Adds a reading to the observation
    fn add(&mut self, reading: &[f64], weight: f64, airmass: f64) {
        // The mean is empty before the first reading
        self.mean.resize(reading.len(), 0.0);
        self.weight += weight;
        let share = weight / self.weight;
        for (mean, z) in self.mean.iter_mut().zip(reading) {
            *mean += share * (z - *mean);
        }
        self.airmass += share * (airmass - self.airmass)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyProperty {
    MagneticField,
    CoreMass,
}

#[derive(Debug, Default)]
pub struct KnownProperties(Vec<BodyProperty>);

impl KnownProperties {
    pub fn knows(&self, property: BodyProperty) -> bool {
        self.0.contains(&property)
    }

    fn learn(&mut self, property: BodyProperty) {
        if !self.knows(property) {
            self.0.push(property);
        }
    }
}

/// Holds what each instrument has measured on each tile of a body
#[derive(Default)]
pub struct Observations {
    /// the tile readings of each instrument
    readings: HashMap<Instrument, Vec<TileObservation>>,
    /// how many readings each tile has had from any instrument
    revisions: Vec<u64>,
}

impl Observations {
    pub fn new(tiles: usize) -> Self {
        Self {
            readings: HashMap::new(),
            revisions: vec![0; tiles],
        }
    }

    pub fn tiles(&self) -> usize {
        self.revisions.len()
    }

    pub fn instruments(&self) -> impl Iterator<Item = Instrument> + '_ {
        self.readings.keys().copied()
    }

    /// Get the readings of `instrument`
    pub fn of(&self, instrument: Instrument) -> Option<&[TileObservation]> {
        self.readings.get(&instrument).map(Vec::as_slice)
    }

    pub fn revision(&self, tile: usize) -> u64 {
        self.revisions[tile]
    }

    pub fn add(
        &mut self,
        instrument: Instrument,
        tile: u32,
        reading: &[f64],
        weight: f64,
        airmass: f64,
    ) {
        assert!(weight > 0.0, "readings have to have some sigma");

        let tiles = self.revisions.len();
        self.readings
            .entry(instrument)
            .or_insert_with(|| vec![TileObservation::default(); tiles])[tile as usize]
            .add(reading, weight, airmass);
        self.revisions[tile as usize] += 1
    }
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
        sun: DVec3,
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
                            let geometry = Geometry::new(hit.normalize(), sun, -dir);
                            Pixel::Body { tile, geometry }
                        }
                        None => Pixel::Space,
                    }
                });
            }
        }
        pixels
    }
}

/// Stop every sensor on a craft and the crafts that are docked to it
pub fn disable_sensors(world: &World, craft: Entity) {
    for (_, (sensor, docking)) in world.query::<(&mut Sensor, &Docking)>().iter() {
        if dock_root(world, docking.host) == craft {
            sensor.enabled = false;
        }
    }
}

/// Get the direction that is up in the sensor view for an orbit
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

    let sun = if body.category == Category::Star {
        // a star makes its own light, so it always looks lit, no matter where you decided to ruin your sensor
        pos.normalize()
    } else {
        // the sun is at the origin
        let body_pos = world
            .get::<&WorldPosition>(parent)
            .expect("every body has a WorldPosition")
            .pos;
        -body_pos.normalize()
    };

    let spin = body.spin_at(t);
    let pixels = sensor.look(
        spin.to_body(pos),
        spin.to_body(orbit_up(&state)),
        spin.to_body(sun),
        body.body_radius,
        &tiles,
        n,
    );
    Some((parent, pixels))
}

/// Get how bright each pixel looks to the sensor, or None if outside the FOV
pub fn pixel_shades(
    world: &World,
    body: Entity,
    instrument: Instrument,
    pixels: &[Pixel],
) -> Vec<Option<f64>> {
    let geomes = world
        .get::<&TrueGeomes>(body)
        .expect("every body has TrueGeomes");
    let air = air_of(world, body);
    let magnetics = world.get::<&Magnetics>(body).ok();
    pixels
        .iter()
        .map(|pixel| match *pixel {
            Pixel::Outside => None,
            Pixel::Space => Some(0.0),
            Pixel::Body {
                tile: Some(tile),
                geometry,
            } => {
                let stack = &geomes.0[tile as usize];
                let magnetics = magnetics
                    .as_deref()
                    .expect("every body with tiles has an Magnetics");
                Some(tile_shade(
                    instrument, body, tile, stack, geometry, air, magnetics,
                ))
            }
            // A body with no tiles has no grains to scatter, just do lambert
            Pixel::Body {
                tile: None,
                geometry,
            } => Some(if instrument.needs_sunlight() {
                light_shade(geometry.cos_incidence.max(0.0))
            } else {
                0.0
            }),
        })
        .collect()
}

fn tile_shade(
    instrument: Instrument,
    body: Entity,
    tile: u32,
    stack: &GeomeStack,
    geometry: Geometry,
    air: AirColumn,
    magnetics: &Magnetics,
) -> f64 {
    // the reading of the first band, scaled from `low` to `high`
    let scaled = |band: usize, low: f64, high: f64| {
        let path = AirPath {
            air,
            airmass: airmass(instrument.needs_sunlight(), geometry),
        };
        let exact = f64::INFINITY; // infinite weight so no noise on the sensor
        let value = reading(
            instrument,
            body,
            tile,
            stack,
            exact,
            path,
            magnetics,
            &mut rand::thread_rng(),
        )[band];
        ((value - low) / (high - low)).clamp(0.0, 1.0)
    };

    match instrument {
        Instrument::IrSpectrometer => {
            light_shade(radiance_factor(stack.single_scattering_albedo(), geometry))
        }
        // from no neutrons to every neutron that dry ground sends
        Instrument::NeutronSpectrometer => scaled(0, 0.0, 1.0),
        // thermal intertia from 1e1 to 1e4
        Instrument::IrRadiometer => scaled(0, 1.0, 4.0),
        // iron, from none to 20 wt%
        Instrument::GammaRaySpectrometer => scaled(2, 0.0, 20.0),
        Instrument::Radar => scaled(0, 0.0, 0.3),
        Instrument::Magnetometer => scaled(2, 0.0, 100.0),
        Instrument::Gravimeter => scaled(0, -300.0, 0.0),
    }
}

fn light_shade(light: f64) -> f64 {
    const WHITE: f64 = 0.8;
    (light / WHITE).min(1.0).cbrt()
}

/// Adds the samples that each sensor that is on takes after `from` and until `to` to the observations of its body
pub fn take_samples(world: &World, from: EphemerisTime, to: EphemerisTime) -> Vec<Entity> {
    const SAMPLE_PIXELS: usize = 8;
    let secs = |t: EphemerisTime| (t - EphemerisTime::epoch()).as_secs();
    let mut rng = rand::thread_rng();
    let mut observed = vec![];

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
                for &property in sensor.instrument.reveals() {
                    world
                        .get::<&mut KnownProperties>(body)
                        .expect("every body has KnownProperties")
                        .learn(property);
                }
                let read_ground = observe(world, body, sensor.instrument, &pixels, &mut rng);
                if read_ground && !observed.contains(&body) {
                    observed.push(body);
                }
            }
        }
    }
    observed
}

/// Adds one sample to the observations of `body`, with each tile weighted by its part of the footprint
fn observe(
    world: &World,
    body: Entity,
    instrument: Instrument,
    pixels: &[Pixel],
    rng: &mut impl Rng,
) -> bool {
    let seen: Vec<(u32, Geometry)> = pixels
        .iter()
        .filter_map(|pixel| match *pixel {
            Pixel::Body {
                tile: Some(tile),
                geometry,
            } => Some((tile, geometry)),
            _ => None,
        })
        .collect();
    if seen.is_empty() {
        return false;
    }

    let geomes = world
        .get::<&TrueGeomes>(body)
        .expect("every body has TrueGeomes");

    let air = air_of(world, body);
    let magnetics = *world
        .get::<&Magnetics>(body)
        .expect("every body with tiles has an Magnetics");
    let sunlit = instrument.needs_sunlight();
    // Map each observed tile to the light it sends from its share of the pixels hitting the body
    let mut footprint: HashMap<u32, (f64, f64)> = HashMap::new();
    for (tile, geometry) in &seen {
        let w = geomes.0[*tile as usize].single_scattering_albedo();
        let share = pixel_weight(sunlit, w, *geometry) / seen.len() as f64;
        let (weight, paths) = footprint.entry(*tile).or_insert((0.0, 0.0));
        *weight += share;
        *paths += share * airmass(sunlit, *geometry);
    }

    let mut observations = world
        .get::<&mut Observations>(body)
        .expect("every body has Observations");
    for (tile, (weight, paths)) in footprint {
        let stack = &geomes.0[tile as usize];
        if weight == 0.0 {
            // a tile in the dark sends no light to read
            continue;
        }
        let path = AirPath {
            air,
            airmass: paths / weight,
        };
        let z = reading(instrument, body, tile, stack, weight, path, &magnetics, rng);
        observations.add(instrument, tile, &z, weight, path.airmass);
    }

    true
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
        .of(instrument)
        .map_or(0, |weights| {
            weights.iter().filter(|&w| w.weight > 0.0).count()
        });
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

fn pixel_weight(needs_sunlight: bool, w: f64, geometry: Geometry) -> f64 {
    if needs_sunlight {
        radiance_factor(w, geometry) / normal_albedo(w)
    } else {
        1.0
    }
}

/// Gives the bands that an IR spectrometer reads from a tile
fn ir_signature(layer: &GeomeRecipe) -> Vec<Band> {
    // How much tiles differ from their geome, as a part of the band depth
    const SPREAD: f64 = 0.03;
    // The smallest standard deviation between tiles
    const FLOOR: f64 = 0.003;

    layer
        .spectrum()
        .band_depths
        .map(|mean| Band {
            mean,
            sigma: SPREAD * mean + FLOOR,
        })
        .into()
}

/// How many epithermal neutrons escape `layer`, relative to how many would escape from dry ground
fn neutron_signature(layer: &GeomeRecipe) -> Vec<Band> {
    // the water-equivalent hydrogen content at which the predicted epithermal neutron count falls to half its dry-ground value
    // (Feldman et al. 2004)
    const W_HALF: f64 = 0.14;
    // how much tiles might differ their geome, as a part of the count
    const SPREAD: f64 = 0.03;
    // the smallest standard deviation between tiles
    const FLOOR: f64 = 0.01;

    let water = Mineral::WaterIce.properties().elements.share(Element::H);
    let w = layer.bulk().elements.share(Element::H) / water;
    let mean = 1.0 / (1.0 + w / W_HALF);
    vec![Band {
        mean,
        sigma: SPREAD * mean + FLOOR,
    }]
}

/// Get the log10 of the thermal interia of the layer
fn radiometer_signature(layer: &GeomeRecipe) -> Vec<Band> {
    const SPREAD: f64 = 0.05;
    vec![Band {
        mean: layer.thermal_inertia().log10(),
        sigma: SPREAD,
    }]
}

/// Get the wt% K, ppm Th, and wt% Fe
fn gamma_signature(layer: &GeomeRecipe) -> Vec<Band> {
    const SPREAD: f64 = 0.1;
    const FLOOR: f64 = 0.05;

    let elements = layer.bulk().elements;
    let potassium = 100.0 * elements.share(Element::K);
    let thorium = 1e6 * elements.share(Element::Th);
    let iron = 100.0 * elements.share(Element::Fe);
    [potassium, thorium, iron]
        .map(|mean| Band {
            mean,
            sigma: SPREAD * mean + FLOOR,
        })
        .into()
}

/// Get the the radio reflectivity of the band
fn radar_signature(layer: &GeomeRecipe) -> Vec<Band> {
    const SPREAD: f64 = 0.1;
    const FLOOR: f64 = 0.005;

    let mean = layer.bulk().dielectric.map_or(1.0, |dielectric| {
        let index = dielectric.permittivity.sqrt();
        // fresnel reflectivity
        ((index - 1.0) / (index + 1.0)).powi(2)
    });
    vec![Band {
        mean,
        sigma: SPREAD * mean + FLOOR,
    }]
}

/// Get the in-phase and quadrature reponses, and the field of the magnetized crust
fn magnetometer_signature(stack: &GeomeStack, magnetics: &Magnetics) -> Vec<Band> {
    const SWING_SPREAD: f64 = 0.01;
    const PATCH_SPREAD: f64 = 0.5;
    const FLOOR: f64 = 0.1;

    let band = |mean: f64, spread: f64| Band {
        mean,
        sigma: spread * mean + FLOOR,
    };

    let conductivity = stack.mantle.recipe().bulk().magnetic.conductivity;
    let outside = magnetics.outside;
    let answer = response(
        conductivity,
        magnetics.radius_m,
        magnetics.radius_m,
        outside.period_s,
    );

    vec![
        band(outside.nanotesla * answer.re, SWING_SPREAD),
        band(-outside.nanotesla * answer.im, SWING_SPREAD),
        band(
            crust_nanotesla(&stack.crust.recipe(), magnetics),
            PATCH_SPREAD,
        ),
    ]
}

/// Get how much more the ground pulls than it would if the mantle came all the way up, in mGal
fn gravimeter_signature(stack: &GeomeStack) -> Vec<Band> {
    const G: f64 = 6.674e-11; // the actual SI G, not the one for our scaled units
    const MGAL_PER_M_S2: f64 = 1e5;
    const KG_M3_PER_G_CM3: f64 = 1e3;
    const SPREAD: f64 = 0.2;
    const FLOOR: f64 = 1.0;

    let crust = stack.crust.recipe();
    let lighter = KG_M3_PER_G_CM3 * (stack.mantle.recipe().bulk().density - crust.bulk().density);
    let t = crust.thickness_m;
    let reach = |depth: f64| depth.hypot(PATCH_RADIUS_M);
    let less = 2.0 * PI * G * lighter * (t - reach(READ_HEIGHT_M + t) + reach(READ_HEIGHT_M)); // (Blakely 1995)
    let mean = -MGAL_PER_M_S2 * less;
    vec![Band {
        mean,
        sigma: SPREAD * mean.abs() + FLOOR,
    }]
}

#[derive(Debug, Clone, Copy)]
pub struct AirPath {
    pub air: AirColumn,
    pub airmass: f64,
}

/// how much air a reading comes through
pub fn airmass(needs_sunlight: bool, geometry: Geometry) -> f64 {
    const STEEPEST: f64 = 0.1; // a path past this slant would run along the ground
    let up = 1.0 / geometry.cos_emission.max(STEEPEST);
    if needs_sunlight {
        1.0 / geometry.cos_incidence.max(STEEPEST) + up
    } else {
        up
    }
}

fn air_of(world: &World, body: Entity) -> AirColumn {
    let Ok(air) = world.get::<&Atmosphere>(body) else {
        return AirColumn::CLEAR;
    };
    let gravity = world
        .get::<&Body>(body)
        .expect("only bodies have air")
        .surface_gravity();
    AirColumn::of(&air, gravity)
}

/// One reading of `instrument` from `tile` of `body`, from a smaple that gives the tile `weight`
pub fn reading(
    instrument: Instrument,
    body: Entity,
    tile: u32,
    stack: &GeomeStack,
    weight: f64,
    path: AirPath,
    magnetics: &Magnetics,
    rng: &mut impl Rng,
) -> Vec<f64> {
    // Give each tile a fixed difference from the mean of its geome
    let mut hasher = DefaultHasher::new();
    (body, tile, instrument).hash(&mut hasher);

    let mut tile_rng = StdRng::seed_from_u64(hasher.finish());

    // Give more noise to a tile that sends less light to the sensor
    let noise = instrument.noise() / weight.sqrt();
    let ground: Vec<f64> = instrument
        .signature_on(stack, magnetics)
        .iter()
        .map(|band| {
            let v: f64 = tile_rng.sample(StandardNormal);
            band.mean + band.sigma * v
        })
        .collect();
    // read the ground through the air, with noise of the sensor
    instrument
        .through_air(&path.air, path.airmass)
        .iter()
        .zip(ground)
        .map(|(effect, ground)| {
            let e: f64 = rng.sample(StandardNormal);
            effect.offset + effect.gain * ground + noise * e
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use nalgebra_glm::vec3;

    use super::*;
    use crate::{
        astro::units::EARTH_RADII_PER_AU,
        render::icosphere::generate,
        sim::{
            atmosphere::rocky,
            bodies::Category,
            geomes::{CrustGeome, MantleGeome, SurfaceGeome},
            magnetics::{OutsideField, EARTH, EUROPA},
            resources::test_world::{host, panel},
        },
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
            rotation_0: 0.0,
            atmos_pressure: 0.0,
            temperature: 100.0,
            core_mass_fraction: 0.3,
            volatiles: 0.0,
            crustal_metals: 0.0,
            tidal_heating: 0.0,
            magnetic_field: None,
            ancient_field: None,
            density: 3.0,
            mu: 1.0,
        }
    }

    /// Makes a craft in orbit around a body with tiles, with a sensor that is turned on
    fn orbiting(watts: f32) -> (World, Entity, Entity) {
        let (mut world, craft) = host();
        let tiles = TileMap::new(generate(2).tile_tris);
        let geomes = TrueGeomes(vec![
            stack(None, CrustGeome::Mafic, MantleGeome::Rock);
            tiles.tris.len()
        ]);
        // The craft is on the side of the body toward the sun
        let noon = WorldPosition {
            pos: vec3(-EARTH_RADII_PER_AU, 0.0, 0.0),
        };
        let observations = Observations::new(tiles.tris.len());
        let body = world.spawn((
            test_body(),
            noon,
            tiles,
            geomes,
            observations,
            EUROPA,
            KnownProperties::default(),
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
            .of(Instrument::IrSpectrometer)
            .map_or(0.0, |tiles| tiles.iter().map(|tile| tile.weight).sum())
    }

    fn ten_cadences(world: &World) {
        let t0 = EphemerisTime::epoch();
        take_samples(world, t0, t0 + EphemerisTime::from_secs(600.0));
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

    const IR: Instrument = Instrument::IrSpectrometer;

    fn stack(surface: Option<SurfaceGeome>, crust: CrustGeome, mantle: MantleGeome) -> GeomeStack {
        GeomeStack {
            surface,
            crust,
            mantle,
        }
    }

    #[test]
    fn frost_hides_the_crust_and_mantle_from_the_ir_spectrometer() {
        let frost = Some(SurfaceGeome::WaterIce);
        assert_eq!(
            IR.signature(&stack(frost, CrustGeome::Mafic, MantleGeome::Iron)),
            IR.signature(&stack(frost, CrustGeome::Anorthositic, MantleGeome::Ocean)),
        );
    }

    #[test]
    fn regolith_makes_the_iron_band_less_deep_but_maria_stay_deeper_than_highlands() {
        let iron = |surface, crust| IR.signature(&stack(surface, crust, MantleGeome::Rock))[0].mean;
        let dust = Some(SurfaceGeome::Regolith);
        let ejecta = Some(SurfaceGeome::ImpactEjecta);
        assert!(iron(dust, CrustGeome::Mafic) < iron(ejecta, CrustGeome::Mafic));
        assert!(iron(dust, CrustGeome::Mafic) > iron(dust, CrustGeome::Anorthositic));
    }

    fn read(tile: u32, weight: f64, rng: &mut StdRng) -> Vec<f64> {
        let fresh_mare = stack(
            Some(SurfaceGeome::ImpactEjecta),
            CrustGeome::Mafic,
            MantleGeome::Rock,
        );
        let clear = AirPath {
            air: AirColumn::CLEAR,
            airmass: 2.0,
        };
        reading(
            IR,
            Entity::DANGLING,
            tile,
            &fresh_mare,
            weight,
            clear,
            &EUROPA,
            rng,
        )
    }

    #[test]
    fn each_tile_differs_from_its_geome_in_its_own_fixed_way() {
        let mut rng = StdRng::seed_from_u64(0);
        // A reading with infinite weight has no noise
        let exact = f64::INFINITY; // had this bug on CAPSTONE once, couldn't figure out why our filter wasn't converging!
        assert_eq!(read(7, exact, &mut rng), read(7, exact, &mut rng));
        assert_ne!(read(7, exact, &mut rng), read(8, exact, &mut rng));
    }

    #[test]
    fn a_tile_that_fills_less_of_the_sample_reads_with_more_noise() {
        let mut rng = StdRng::seed_from_u64(0);
        let exact = read(7, f64::INFINITY, &mut rng)[0];
        let mut spread = |weight| {
            (0..1000)
                .map(|_| (read(7, weight, &mut rng)[0] - exact).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        assert!(spread(0.01) > 5.0 * spread(1.0));
    }

    #[test]
    fn a_tile_observation_is_the_weighted_mean_of_its_readings() {
        let mut tile = TileObservation::default();
        tile.add(&[1.0, 10.0], 1.0, 2.0);
        tile.add(&[4.0, 40.0], 0.5, 5.0);
        assert_eq!(tile.weight, 1.5);
        assert!((tile.mean[0] - 2.0).abs() < 1e-12);
        assert!((tile.mean[1] - 20.0).abs() < 1e-12);
        assert!((tile.airmass - 3.0).abs() < 1e-12);
    }

    #[test]
    fn each_tile_that_the_sensor_sees_gets_a_mean_in_every_band() {
        let (world, _, body) = orbiting(0.0);
        ten_cadences(&world);
        let observations = world.get::<&Observations>(body).unwrap();
        for tile in observations
            .of(IR)
            .unwrap()
            .iter()
            .filter(|tile| tile.weight > 0.0)
        {
            assert_eq!(tile.mean.len(), 3);
            assert!(tile.airmass >= 2.0);
        }
    }

    #[test]
    fn taking_samples_gives_the_body_that_the_sensor_observed() {
        let (world, _, body) = orbiting(0.0);
        let t0 = EphemerisTime::epoch();
        assert_eq!(
            take_samples(&world, t0, t0 + EphemerisTime::from_secs(600.0)),
            vec![body]
        );
    }

    #[test]
    fn from_far_away_the_body_is_a_disk_in_space() {
        let no_tiles = TileMap::new(vec![]);
        let view = sensor(10.0).look(
            vec3(16.0, 0.0, 0.0),
            vec3(0.0, 0.0, 1.0),
            vec3(1.0, 0.0, 0.0),
            1.0,
            &no_tiles,
            N,
        );
        assert!(matches!(view[8 * N + 8], Pixel::Body { tile: None, .. }));
        assert_eq!(view[8 * N], Pixel::Space);
        assert_eq!(view[0], Pixel::Outside);
    }

    #[test]
    fn the_top_of_the_view_is_the_up_side_of_the_body() {
        let tiles = TileMap::new(generate(2).tile_tris);
        let view = sensor(60.0).look(
            vec3(1.5, 0.0, 0.0),
            vec3(0.0, 0.0, 1.0),
            vec3(1.0, 0.0, 0.0),
            1.0,
            &tiles,
            N,
        );
        let latitude = |pixel: Pixel| match pixel {
            Pixel::Body {
                tile: Some(tile), ..
            } => tiles.latitude(tile),
            other => panic!("expected a tile, got {other:?}"),
        };
        assert!(latitude(view[N / 2]) > 0.0);
        assert!(latitude(view[(N - 1) * N + N / 2]) < 0.0);
    }

    #[test]
    fn a_sensor_over_the_night_side_reads_nothing() {
        let (world, _, body) = orbiting(0.0);
        world.get::<&mut WorldPosition>(body).unwrap().pos = vec3(EARTH_RADII_PER_AU, 0.0, 0.0);
        ten_cadences(&world);
        let observations = world.get::<&Observations>(body).unwrap();
        assert!((0..observations.tiles()).all(|tile| observations.revision(tile) == 0));
    }

    /// Gets the geometry at the middle and near the edge of a far body, with the sun toward `sun`
    fn middle_and_edge(sun: DVec3) -> (Geometry, Geometry) {
        let no_tiles = TileMap::new(vec![]);
        let view = sensor(10.0).look(
            vec3(16.0, 0.0, 0.0),
            vec3(0.0, 0.0, 1.0),
            sun,
            1.0,
            &no_tiles,
            N,
        );
        let geometry = |pixel: Pixel| match pixel {
            Pixel::Body { geometry, .. } => geometry,
            other => panic!("expected the body, got {other:?}"),
        };
        (geometry(view[8 * N + 8]), geometry(view[8 * N + 13]))
    }

    #[test]
    fn the_night_side_faces_away_from_the_sun() {
        let (middle, edge) = middle_and_edge(vec3(-1.0, 0.0, 0.0));
        assert!(middle.cos_incidence < 0.0 && edge.cos_incidence < 0.0);
    }

    #[test]
    fn the_sensor_sees_the_edge_of_the_body_at_a_slant() {
        let (middle, edge) = middle_and_edge(vec3(1.0, 0.0, 0.0));
        assert!(middle.cos_emission > 0.95);
        assert!(edge.cos_emission < middle.cos_emission);
    }

    #[test]
    fn a_star_looks_lit_from_wherever_the_sensor_is() {
        let (world, _, body) = orbiting(0.0);
        world.get::<&mut Body>(body).unwrap().category = Category::Star;
        // The sun sits at the origin
        world.get::<&mut WorldPosition>(body).unwrap().pos = DVec3::zeros();
        let module = world.query::<&Sensor>().iter().next().unwrap().0;
        let (_, pixels) = sensor_pixels(&world, module, EphemerisTime::epoch(), N).unwrap();
        let Pixel::Body { geometry, .. } = pixels[8 * N + 8] else {
            panic!("expected the star");
        };
        assert!(geometry.cos_incidence > 0.99);
    }

    #[test]
    fn each_sample_spreads_at_most_one_unit_of_weight_over_the_tiles_it_sees() {
        let (world, _, body) = orbiting(0.0);
        ten_cadences(&world);
        assert!((5.0..=10.0).contains(&total_weight(&world, body)));
    }

    #[test]
    fn a_half_powered_sensor_samples_half_as_often() {
        let (full, _, full_body) = orbiting(0.0);
        ten_cadences(&full);
        let (mut half, craft, half_body) = orbiting(100.0);
        panel(&mut half, craft, 50.0);
        ten_cadences(&half);
        let ratio = total_weight(&half, half_body) / total_weight(&full, full_body);
        assert!((ratio - 0.5).abs() < 0.01);
    }

    #[test]
    fn a_tile_seen_from_straight_above_with_the_sun_behind_the_sensor_gets_a_full_sample() {
        let (world, _, body) = orbiting(0.0);
        let pixels = [Pixel::Body {
            tile: Some(0),
            geometry: Geometry::OVERHEAD,
        }];
        observe(&world, body, IR, &pixels, &mut StdRng::seed_from_u64(0));
        assert_eq!(
            world.get::<&Observations>(body).unwrap().of(IR).unwrap()[0].weight,
            1.0
        );
    }

    #[test]
    fn a_pixel_looks_as_bright_as_its_tile_in_that_light() {
        let (world, _, body) = orbiting(0.0);
        let pixels = [
            Pixel::Outside,
            Pixel::Space,
            Pixel::Body {
                tile: Some(0),
                geometry: Geometry::OVERHEAD,
            },
        ];
        let w = stack(None, CrustGeome::Mafic, MantleGeome::Rock).single_scattering_albedo();
        assert_eq!(
            pixel_shades(&world, body, IR, &pixels),
            vec![None, Some(0.0), Some(light_shade(normal_albedo(w)))]
        );
    }

    #[test]
    fn the_ground_turns_under_the_sensor() {
        let (world, _, _) = orbiting(0.0);
        let module = world.query::<&Sensor>().iter().next().unwrap().0;
        let middle_tile = |t| match sensor_pixels(&world, module, t, N).unwrap().1[8 * N + 8] {
            Pixel::Body { tile, .. } => tile,
            other => panic!("expected the body, got {other:?}"),
        };
        let t0 = EphemerisTime::epoch();
        // The craft moves too little in a quarter of a day to see a new tile by itself
        assert_ne!(
            middle_tile(t0),
            middle_tile(t0 + EphemerisTime::from_secs(6.0 * 3600.0))
        );
    }

    #[test]
    fn light_from_straight_above_goes_through_the_air_twice_but_a_grazing_path_stops_growing() {
        assert_eq!(airmass(true, Geometry::OVERHEAD), 2.0);
        let grazing = Geometry {
            cos_incidence: 0.01,
            cos_emission: 1.0,
            cos_phase: 0.0,
        };
        assert_eq!(airmass(true, grazing), 11.0);
    }

    #[test]
    fn each_reading_counts_up_the_revision_of_its_tile_and_no_other() {
        let mut observations = Observations::new(2);
        observations.add(IR, 1, &[0.1, 0.2, 0.3], 0.5, 2.0);
        observations.add(IR, 1, &[0.1, 0.2, 0.3], 0.5, 2.0);
        assert_eq!(observations.revision(0), 0);
        assert_eq!(observations.revision(1), 2);
        assert_eq!(observations.of(IR).unwrap()[1].weight, 1.0);
    }

    #[test]
    fn a_signal_from_the_ground_itself_crosses_the_air_once_and_needs_no_sun() {
        let night = Geometry {
            cos_incidence: -0.5,
            cos_emission: 0.5,
            cos_phase: 0.0,
        };
        assert_eq!(airmass(false, night), 2.0);
        assert_eq!(pixel_weight(false, 0.3, night), 1.0);
        assert_eq!(pixel_weight(true, 0.3, night), 0.0);
    }

    #[test]
    fn clear_air_lets_the_ground_through_as_it_is() {
        let effects = IR.through_air(&AirColumn::CLEAR, 2.0);
        assert!(effects.iter().all(|e| *e
            == AirEffect {
                offset: 0.0,
                gain: 1.0
            }));
    }

    const NEUTRONS: Instrument = Instrument::NeutronSpectrometer;

    #[test]
    fn dry_ground_reads_every_neutron_and_ice_about_an_eighth() {
        let dry = stack(None, CrustGeome::Basaltic, MantleGeome::Rock);
        let ice = stack(None, CrustGeome::Ice, MantleGeome::Rock);
        assert_eq!(NEUTRONS.signature(&dry)[0].mean, 1.0);
        assert!((0.1..0.15).contains(&NEUTRONS.signature(&ice)[0].mean));
    }

    #[test]
    fn neutrons_see_the_ice_crust_under_frost_that_hides_it_from_the_ir_spectrometer() {
        let frost = Some(SurfaceGeome::WaterIce);
        let on_ice = stack(frost, CrustGeome::Ice, MantleGeome::Rock);
        let on_rock = stack(frost, CrustGeome::Basaltic, MantleGeome::Rock);
        assert_eq!(IR.signature(&on_ice), IR.signature(&on_rock));
        let neutrons = |s| NEUTRONS.signature(&s)[0].mean;
        assert!(neutrons(on_ice) < 0.5 * neutrons(on_rock));
    }

    #[test]
    fn the_air_of_earth_stops_neutrons_but_the_air_of_mars_lets_most_through() {
        let earth = AirColumn::of(&rocky(255.0, 288.0, 1.013), 9.81);
        let mars = AirColumn::of(&rocky(206.0, 210.0, 0.006), 3.72);
        assert!(NEUTRONS.through_air(&earth, 1.0)[0].gain < 1e-3);
        assert!(NEUTRONS.through_air(&mars, 1.0)[0].gain > 0.85);
    }

    #[test]
    fn a_neutron_spectrometer_reads_the_night_side() {
        let (mut world, _, body) = orbiting(0.0);
        world.get::<&mut WorldPosition>(body).unwrap().pos = vec3(EARTH_RADII_PER_AU, 0.0, 0.0);
        for (_, sensor) in world.query_mut::<&mut Sensor>() {
            sensor.instrument = NEUTRONS;
        }
        ten_cadences(&world);
        let observations = world.get::<&Observations>(body).unwrap();
        assert!(observations
            .of(NEUTRONS)
            .unwrap()
            .iter()
            .any(|tile| tile.weight > 0.0));
    }

    const RADIOMETER: Instrument = Instrument::IrRadiometer;

    #[test]
    fn the_radiometer_tells_dust_from_blocky_ejecta_from_bedrock() {
        let inertia = |surface| {
            let reading =
                RADIOMETER.signature(&stack(surface, CrustGeome::Mafic, MantleGeome::Rock));
            10f64.powf(reading[0].mean)
        };
        // about 50 for lunar regolith (Hayne et al. 2017), and over 1200 for bedrock on Mars (Edwards et al. 2009)
        assert!((30.0..80.0).contains(&inertia(Some(SurfaceGeome::Regolith))));
        assert!((300.0..1200.0).contains(&inertia(Some(SurfaceGeome::ImpactEjecta))));
        assert!(inertia(None) > 1200.0);
    }

    #[test]
    fn a_cloud_deck_hides_the_swing_between_day_and_night() {
        let venus = AirColumn::of(&rocky(300.0, 737.0, 92.0), 8.87);
        let effect = RADIOMETER.through_air(&venus, 1.0)[0];
        assert_eq!(effect.gain, 0.0);
        assert_eq!(effect.offset, 4.0);
    }

    #[test]
    fn the_neutron_scope_shows_ice_dark_and_the_night_side_as_well_as_the_day() {
        let shade = |crust, cos_incidence| {
            let geometry = Geometry {
                cos_incidence,
                ..Geometry::OVERHEAD
            };
            let ground = stack(None, crust, MantleGeome::Rock);
            tile_shade(
                NEUTRONS,
                Entity::DANGLING,
                0,
                &ground,
                geometry,
                AirColumn::CLEAR,
                &EUROPA,
            )
        };
        assert!(shade(CrustGeome::Ice, 1.0) < 0.2);
        assert!(shade(CrustGeome::Basaltic, 1.0) > 0.8);
        assert_eq!(
            shade(CrustGeome::Basaltic, -1.0),
            shade(CrustGeome::Basaltic, 1.0)
        );
    }

    #[test]
    fn the_radiometer_scope_shows_dust_darker_than_bedrock() {
        let shade = |surface| {
            let ground = stack(surface, CrustGeome::Mafic, MantleGeome::Rock);
            let clear = AirColumn::CLEAR;
            tile_shade(
                RADIOMETER,
                Entity::DANGLING,
                0,
                &ground,
                Geometry::OVERHEAD,
                clear,
                &EUROPA,
            )
        };
        assert!(shade(Some(SurfaceGeome::Regolith)) < 0.3);
        assert!(shade(None) > 0.7);
    }

    const GAMMA: Instrument = Instrument::GammaRaySpectrometer;

    #[test]
    fn gamma_rays_show_felsic_rich_in_potassium_and_thorium_and_mare_rich_in_iron() {
        let read = |crust| GAMMA.signature(&stack(None, crust, MantleGeome::Rock));
        let [k, th, _] = [0, 1, 2].map(|band| read(CrustGeome::Felsic)[band].mean);
        assert!(k > 2.0 && th > 5.0);
        let iron = |crust| read(crust)[2].mean;
        assert!(iron(CrustGeome::Mafic) > 1.5 * iron(CrustGeome::Basaltic));
    }

    #[test]
    fn the_air_of_mars_lets_about_half_the_gamma_rays_through_and_the_air_of_earth_none() {
        let earth = AirColumn::of(&rocky(255.0, 288.0, 1.013), 9.81);
        let mars = AirColumn::of(&rocky(206.0, 210.0, 0.006), 3.72);
        assert!(GAMMA.through_air(&earth, 1.0)[0].gain < 1e-20);
        assert!((0.3..0.6).contains(&GAMMA.through_air(&mars, 1.0)[0].gain));
    }

    const RADAR: Instrument = Instrument::Radar;

    #[test]
    fn radar_reads_ilmenite_rich_mare_brighter_than_basalt_and_dust_dimmer_than_bare_rock() {
        let reflectivity =
            |surface, crust| RADAR.signature(&stack(surface, crust, MantleGeome::Rock))[0].mean;
        let bare_mare = reflectivity(None, CrustGeome::Mafic);
        assert!(bare_mare > 1.15 * reflectivity(None, CrustGeome::Basaltic));
        assert!(reflectivity(Some(SurfaceGeome::Regolith), CrustGeome::Mafic) < 0.6 * bare_mare);
    }

    #[test]
    fn ice_reflects_about_eight_percent_of_radar_and_metal_all_of_it() {
        // ice with a permittivity of 3.15 reflects 7.9% (Fresnel)
        let ice = RADAR.signature(&stack(None, CrustGeome::Ice, MantleGeome::Rock))[0].mean;
        assert!((0.06..0.09).contains(&ice));
        assert_eq!(radar_signature(&MantleGeome::Iron.recipe())[0].mean, 1.0);
    }

    #[test]
    fn radar_sees_through_the_air_and_clouds_of_venus() {
        let venus = AirColumn::of(&rocky(300.0, 737.0, 92.0), 8.87);
        let clear = AirEffect {
            offset: 0.0,
            gain: 1.0,
        };
        assert_eq!(RADAR.through_air(&venus, 1.0), vec![clear]);
    }

    const MAGNETOMETER: Instrument = Instrument::Magnetometer;

    #[test]
    fn the_magnetometer_reads_an_ocean_lagging_iron_in_step_and_rock_not_at_all() {
        let field = |mantle| {
            let ice = stack(None, CrustGeome::Ice, mantle);
            let bands = MAGNETOMETER.signature_on(&ice, &EUROPA);
            (bands[0].mean, bands[1].mean)
        };
        let (ocean, ocean_lag) = field(MantleGeome::Ocean);
        let (iron, iron_lag) = field(MantleGeome::Iron);
        let (rock, rock_lag) = field(MantleGeome::Rock);
        assert!(ocean > 0.8 * 200.0 && ocean_lag > 5.0);
        assert!(iron > ocean && iron_lag < 0.1);
        assert!(rock < 0.1 && rock_lag < 0.1);
    }

    #[test]
    fn a_body_with_no_swinging_field_around_it_gives_the_magnetometer_nothing() {
        let still = Magnetics {
            outside: OutsideField {
                nanotesla: 0.0,
                ..EUROPA.outside
            },
            ..EUROPA
        };
        let ocean = stack(None, CrustGeome::Ice, MantleGeome::Ocean);
        assert!(MAGNETOMETER
            .signature_on(&ocean, &still)
            .iter()
            .all(|band| band.mean == 0.0));
    }

    #[test]
    fn a_magnetometer_finds_out_the_field_of_the_body_it_orbits() {
        let (mut world, _, body) = orbiting(0.0);
        for (_, sensor) in world.query_mut::<&mut Sensor>() {
            sensor.instrument = Instrument::Magnetometer;
        }
        ten_cadences(&world);
        let known = world.get::<&KnownProperties>(body).unwrap();
        assert!(known.knows(BodyProperty::MagneticField));
    }

    #[test]
    fn the_magnetometer_reads_continents_above_sea_floors_and_mare_not_at_all() {
        let crust = |crust| {
            let bands = MAGNETOMETER.signature_on(&stack(None, crust, MantleGeome::Rock), &EARTH);
            bands[2].mean
        };
        let continent = crust(CrustGeome::Felsic);
        let sea_floor = crust(CrustGeome::Basaltic);
        let mare = crust(CrustGeome::Mafic);
        assert!(continent > 2.0 * sea_floor);
        assert!(sea_floor > 10.0);
        assert!(mare < 1.0);
    }

    const GRAVIMETER: Instrument = Instrument::Gravimeter;

    /// Gives what the gravimeter reads over bare `crust` on `mantle`, in mGal
    fn pull(crust: CrustGeome, mantle: MantleGeome) -> f64 {
        GRAVIMETER.signature(&stack(None, crust, mantle))[0].mean
    }

    #[test]
    fn thick_light_highlands_pull_hundreds_of_mgal_less_than_mare() {
        // the highlands of the Moon pull a few hundred mGal less than the maria (Wieczorek et al. 2013)
        let highlands = pull(CrustGeome::Anorthositic, MantleGeome::Rock);
        let mare = pull(CrustGeome::Mafic, MantleGeome::Rock);
        assert!(highlands < -150.0);
        assert!(mare > -20.0);
    }

    #[test]
    fn ice_over_an_ocean_pulls_far_more_than_ice_over_rock() {
        let ocean = pull(CrustGeome::Ice, MantleGeome::Ocean);
        let rock = pull(CrustGeome::Ice, MantleGeome::Rock);
        assert!(ocean > -100.0);
        assert!(rock < -300.0);
    }

    #[test]
    fn a_gravimeter_finds_out_the_core_of_the_body_it_orbits() {
        let (mut world, _, body) = orbiting(0.0);
        for (_, sensor) in world.query_mut::<&mut Sensor>() {
            sensor.instrument = GRAVIMETER;
        }
        ten_cadences(&world);
        let known = world.get::<&KnownProperties>(body).unwrap();
        assert!(known.knows(BodyProperty::CoreMass));
    }
}
