use std::{
    f64::consts::{PI, TAU},
    ops::Range,
};

use rand::{seq::SliceRandom, Rng, SeedableRng};
use rand_distr::{Distribution, Exp1, WeightedIndex};

use crate::{
    astro::{
        epoch::EphemerisTime,
        state::State,
        units::{EARTH_MASSES_PER_SUN_MASS, EARTH_RADII_PER_AU, G, HOURS_PER_YEAR, SUN_MU},
    },
    sim::bodies::{greenhouse_factor, Body, Category, Dipole},
};

const DENSITY_IRON_G_CM3: f64 = 7.8;
const DENSITY_ROCK_G_CM3: f64 = 3.5;
const DENSITY_ICE_G_CM3: f64 = 0.92;

const EARTH_DENSITY_G_CM3: f64 = 5.51;

const BULK_IRON: f64 = 0.35; // rocky bodies are about a third iron overall

const ICE_LINE_AU: f64 = 2.0; // for a sun-like star, which we assume

const GAS_PLANETS: usize = 4;
const EARTHS: usize = 1;

// the (mass, radius) of key planets, relative to earth
const NEPTUNE: (f64, f64) = (17.15, 3.86);
const SATURN: (f64, f64) = (95.16, 9.14);
const JUPITER: (f64, f64) = (317.8, 10.97);

/// the pressure that hydrogen around a sub-neptune meets its rock (Young et al 2004)
const ENVELOPE_BAR: f64 = 1e4;

const CORE_SPREAD: f64 = 0.05;

pub struct BodySystem {
    pub(crate) planet: (Body, State),
    pub(crate) moons: Vec<(Body, State)>,
    pub(crate) seen: Vec<Seen>,
}

/// what can the player tell about a planet from just looking at it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    dist_from_sun: f64,
    body_radius: f64,
    rotation_period_hours: f64,
    ice_retention: f64,
}

impl Seen {
    fn of(body: &Body, dist_from_sun: f64, ice_retention: f64) -> Self {
        Self {
            dist_from_sun,
            body_radius: body.body_radius,
            rotation_period_hours: body.rotation_period_hours,
            ice_retention,
        }
    }
}

/// All the potential bodies that could be generated given the observable environmental properties
pub fn lookalikes(seen: &Seen) -> Vec<Body> {
    const CORE_STEPS: usize = 11;
    // the step of the air pressure sweep
    const LOG_BAR_STEP: f64 = 0.05;

    assert!(
        !has_envelope(seen.body_radius, seen.dist_from_sun),
        "only a body with ground has lookalikes"
    );

    let t_eq = calculate_bare_temperature(seen.dist_from_sun);
    let mut bodies = vec![];
    for variation in sweep(-CORE_SPREAD..CORE_SPREAD, CORE_STEPS) {
        let core_mass_fraction = core_mass_fraction(seen.dist_from_sun, variation);
        let mut body = build_body(
            seen.dist_from_sun,
            Size::Radius(seen.body_radius),
            core_mass_fraction,
            seen.ice_retention,
        );
        body.rotation_period_hours = seen.rotation_period_hours;
        let magnetic = has_magnetic_field(
            body.body_radius,
            core_mass_fraction,
            body.rotation_period_hours,
        );
        let classes = atmos_classes(
            magnetic,
            body.body_radius,
            body.density,
            t_eq,
            seen.dist_from_sun,
        );
        for (class, weight) in classes {
            if weight == 0.0 {
                continue; // the generator doens't draw this class
            }
            let log_bar = class.log_bar();
            let steps = ((log_bar.end - log_bar.start) / LOG_BAR_STEP).ceil() as usize + 1;
            for log in sweep(log_bar, steps) {
                set_air(&mut body, seen.dist_from_sun, 10f64.powf(log));
                bodies.push(body);
            }
        }
    }
    bodies
}

fn sweep(range: Range<f64>, steps: usize) -> impl Iterator<Item = f64> {
    (0..steps).map(move |i| range.start + (range.end - range.start) * i as f64 / (steps - 1) as f64)
}

enum AtmosClass {
    Airless,
    Thin,
    Temperate,
    Runaway,
}

impl AtmosClass {
    fn log_bar(&self) -> Range<f64> {
        match self {
            AtmosClass::Airless => -8.0..-4.0,
            AtmosClass::Thin => -3.0..-1.3,
            AtmosClass::Temperate => -0.5..0.8,
            AtmosClass::Runaway => 1.0..2.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Size {
    Radius(f64),
    GiantMass(f64),
}

impl Size {
    fn radius(self) -> f64 {
        match self {
            Size::Radius(radius) => radius,
            Size::GiantMass(mass) => giant_radius(mass),
        }
    }
}

struct SizeBin {
    /// the range of body radii, or None for giant
    radii: Option<(f64, f64)>,
    /// how likely these are
    weight: (f64, f64),
}

const PLANET_SIZES: &[SizeBin] = &[
    // dwarfs, which seldom last close in, but many lie out past the giants like Pluto
    SizeBin {
        radii: Some((0.1, 0.3)),
        weight: (2.0, 12.0),
    },
    // Mercury to Mars
    SizeBin {
        radii: Some((0.3, 0.8)),
        weight: (24.0, 5.0),
    },
    // Earths and super-Earths, the first of the two peaks close in (Fulton et al. 2017)
    SizeBin {
        radii: Some((0.8, 1.5)),
        weight: (14.0, 3.0),
    },
    // starlight strips the air from planets this size, so few are left close in (Fulton et al. 2017)
    SizeBin {
        radii: Some((1.5, 1.9)),
        weight: (1.5, 0.5),
    },
    // sub-Neptunes, the second peak
    SizeBin {
        radii: Some((1.9, 3.0)),
        weight: (0.0, 1.0),
    },
    // few planets close in are bigger than three Earths (Kite et al. 2019)
    SizeBin {
        radii: Some((3.0, 4.0)),
        weight: (0.0, 2.0),
    },
    // giants, common past the ice line like those of the Sun, and rare close in once neighbors pull the sizes (Cumming et al. 2008)
    SizeBin {
        radii: None,
        weight: (0.0, 20.0),
    },
];

pub fn generate() -> (Vec<BodySystem>, usize) {
    let mut rng = rand::rngs::StdRng::from_entropy();

    loop {
        let (planets, starter) = generate_system(&mut rng);
        let Some(starter) = starter else { continue };

        if !has_planet(&planets, &[Category::EarthLike], EARTHS) {
            continue;
        }
        if !has_planet(
            &planets,
            &[Category::MiniNeptune, Category::GasGiant],
            GAS_PLANETS,
        ) {
            continue;
        }
        if planets.len() < 5 {
            continue;
        }

        break (planets, starter);
    }
}

fn generate_system(rng: &mut impl Rng) -> (Vec<BodySystem>, Option<usize>) {
    let mut planets: Vec<BodySystem> = vec![];
    let mut starter: Option<usize> = None;

    let mut orbital_radius_au = rng.gen_range(0.1..0.4); // in AU
    let mut inner_spacing = f64::INFINITY;
    while orbital_radius_au < 35.0 {
        let orbital_radius_earth_radii = orbital_radius_au * EARTH_RADII_PER_AU;
        let size = if (3.0..5.0).contains(&orbital_radius_au) && starter.is_none() {
            starter = Some(planets.len());
            Size::GiantMass(NEPTUNE.0)
        } else {
            let neighbor = planets.last().map(|inner| inner.planet.0.body_radius);

            let count = |categories: &[Category]| {
                planets
                    .iter()
                    .filter(|system| categories.contains(&system.planet.0.category))
                    .count()
            };
            let gas_left = GAS_PLANETS
                - count(&[Category::MiniNeptune, Category::GasGiant])
                - starter.is_none() as usize;
            let earths_left = EARTHS - count(&[Category::EarthLike, Category::SuperEarth]);
            let au = orbital_radius_au;
            let allowed = |size: &Size| {
                let radius = size.radius();
                if has_envelope(radius, au) {
                    gas_left > 0
                } else if au >= ICE_LINE_AU && gas_left > 0 {
                    // the giants take the first places past the ice line
                    false
                } else if radius >= 0.8 {
                    earths_left > 0
                } else {
                    true
                }
            };

            sample_size(rng, orbital_radius_au, neighbor, &allowed)
        };

        let mut planet = generate_planet(rng, orbital_radius_au, size, None, None, 1.0);
        let planet_inclination =
            (6.0f64 / (0.5 + planet.body_radius)).to_radians() * rng.gen::<f64>().powf(2.0);
        let spacing = compute_spacing(rng, orbital_radius_au, planet.mass());
        let room = spacing.min(inner_spacing) / (3.0 * orbital_radius_au); // don't let neighbors cross
        let planet_eccentricity = sample_eccentricity(rng, planet.body_radius).min(room);
        let spin = spin_after_tides(rng, &planet, orbital_radius_au, planet_eccentricity);
        set_spin(rng, &mut planet, orbital_radius_au, spin);

        let planet_raan = rng.gen_range(0.0..2.0 * PI);
        let initial_state = State::from_kepler(
            orbital_radius_earth_radii,
            planet_eccentricity,
            planet_inclination,
            planet_raan,
            rng.gen_range(0.0..2.0 * PI),
            rng.gen_range(0.0..2.0 * PI),
            EphemerisTime::new(0),
            SUN_MU,
        );

        let planet_au = orbital_radius_au;

        orbital_radius_au += spacing;
        inner_spacing = spacing;

        let roche_limit = 2.44 * planet.body_radius * (planet.density).powf(1.0 / 3.0);
        let hill_sphere = orbital_radius_earth_radii
            * (planet.mass() / (3.0 * EARTH_MASSES_PER_SUN_MASS)).powf(1.0 / 3.0);

        let synchronous = (planet.mu / planet.spin_rate().powi(2)).cbrt();
        let orbits = moon_orbits(
            rng,
            roche_limit.max(synchronous),
            hill_sphere * 0.5,
            max_moons(planet.body_radius),
        );
        let masses = moon_masses(rng, &planet, planet_au, orbits.len());

        let mut moons = vec![];
        let mut seen = vec![Seen::of(&planet, planet_au, 1.0)];
        for (moon_orbital_radius, mass) in orbits.into_iter().zip(masses) {
            let ice_retention = tidal_ice_retention(moon_orbital_radius, roche_limit);
            let mut moon = generate_moon(rng, planet_au, mass, ice_retention);
            let moon_initial_state = State::from_kepler(
                moon_orbital_radius,
                rng.gen_range(0.0..0.02),
                (0.6_f64.to_radians()) * rng.gen::<f64>().powf(2.0) + planet_inclination, // TODO: This should be from the planets axial tilt, when we add that
                planet_raan,
                rng.gen_range(0.0..2.0 * PI),
                rng.gen_range(0.0..2.0 * PI),
                EphemerisTime::new(0),
                planet.mu,
            );
            // set the moon to be tidally locked
            let locked = moon_initial_state.period(planet.mu).unwrap() * HOURS_PER_YEAR;
            set_spin(rng, &mut moon, planet_au, locked);
            seen.push(Seen::of(&moon, planet_au, ice_retention));
            moons.push((moon, moon_initial_state));
        }

        planets.push(BodySystem {
            planet: (planet, initial_state),
            moons,
            seen,
        });
    }

    (planets, starter)
}

fn generate_planet(
    rng: &mut impl Rng,
    dist_from_sun: f64,
    size: Size,
    core_mass_fraction: Option<f64>,
    rotation_period_hours: Option<f64>,
    ice_retention: f64,
) -> Body {
    let core_mass_fraction =
        core_mass_fraction.unwrap_or(sample_core_mass_fraction(rng, dist_from_sun));
    let mut body = build_body(dist_from_sun, size, core_mass_fraction, ice_retention);
    let envelope = has_envelope(body.body_radius, dist_from_sun);
    let rotation_period_hours = rotation_period_hours.unwrap_or(sample_rotation_period_hours(
        rng,
        body.body_radius,
        body.density,
        envelope,
    ));
    body.rotation_0 = rng.gen_range(0.0..2.0 * PI);
    set_spin(rng, &mut body, dist_from_sun, rotation_period_hours);
    body
}

fn build_body(dist_from_sun: f64, size: Size, core_mass_fraction: f64, ice_retention: f64) -> Body {
    let body_radius = size.radius();
    let envelope = has_envelope(body_radius, dist_from_sun);
    let category = categorize_planet(body_radius, envelope);
    let volatiles = sample_ice_fraction(dist_from_sun, body_radius) * ice_retention;
    let f_iron = core_mass_fraction * (1.0 - volatiles);
    // oxygen binds to iron in development and prevents it from sinking to the core
    let crustal_metals = (BULK_IRON - core_mass_fraction).max(0.0) * (1.0 - volatiles);
    let density = match size {
        Size::Radius(_) => estimate_density(category, body_radius, f_iron, volatiles),
        Size::GiantMass(mass) => EARTH_DENSITY_G_CM3 * mass / body_radius.powi(3),
    };

    pub fn mass(density: f64, body_radius: f64) -> f64 {
        (density / EARTH_DENSITY_G_CM3) * body_radius.powi(3)
    }
    let mu = G * mass(density, body_radius);

    Body {
        category,
        body_radius,
        rotation_period_hours: 0.0, // to be set in set_spin
        rotation_0: 0.0,            // drawn in generate_planet
        temperature: calculate_bare_temperature(dist_from_sun),
        atmos_pressure: 0.0, // to be set in set_spin
        core_mass_fraction,
        volatiles,
        crustal_metals,
        tidal_heating: 1.0 - ice_retention, // tides boil off a moon's ice TODO: Real tidal heating drops off much faster than this
        magnetic_field: None,               // to be set in set_spin
        ancient_field: None,                // to be set in set_spin
        density,
        mu,
    }
}

fn set_spin(rng: &mut impl Rng, body: &mut Body, dist_from_sun: f64, rotation_period_hours: f64) {
    body.rotation_period_hours = rotation_period_hours;
    body.magnetic_field = has_magnetic_field(
        body.body_radius,
        body.core_mass_fraction,
        rotation_period_hours,
    )
    .then(|| sample_dipole(rng, body.body_radius));
    body.ancient_field = match body.magnetic_field {
        Some(dipole) => Some(dipole.surface_tesla),
        None if had_early_dynamo(body.body_radius, dist_from_sun) => {
            Some(sample_dipole(rng, body.body_radius).surface_tesla)
        }
        None => None,
    };

    let atmos_pressure = if has_envelope(body.body_radius, dist_from_sun) {
        ENVELOPE_BAR
    } else {
        sample_atmos_pressure(
            rng,
            body.magnetic_field.is_some(),
            body.body_radius,
            body.density,
            calculate_bare_temperature(dist_from_sun),
            dist_from_sun,
        )
    };
    set_air(body, dist_from_sun, atmos_pressure);
}

fn set_air(body: &mut Body, dist_from_sun: f64, atmos_pressure: f64) {
    body.atmos_pressure = atmos_pressure;
    body.temperature = apply_greenhouse(calculate_bare_temperature(dist_from_sun), atmos_pressure);
}

fn moon_orbits(rng: &mut impl Rng, innermost: f64, outermost: f64, max: usize) -> Vec<f64> {
    const RESONANCES: &[(f64, f64)] = &[
        (2.0 / 1.0, 6.0), // 1.587
        (3.0 / 2.0, 3.0), // 1.310
        (5.0 / 3.0, 2.0), // 1.406
        (5.0 / 2.0, 2.0), // 1.842
        (7.0 / 4.0, 1.0), // 1.452
        (3.0 / 1.0, 1.0), // 2.080
    ];
    let mut orbits = vec![];
    let mut orbit = rng.gen_range(1.2..2.5) * innermost;
    while orbit < outermost && orbits.len() < max {
        orbits.push(orbit);
        let (period_ratio, _) = RESONANCES
            .choose_weighted(&mut *rng, |(_, weight)| *weight)
            .expect("every resonance has a weight");
        orbit *= period_ratio.powf(2.0 / 3.0);
    }
    orbits
}

fn moon_masses(
    rng: &mut impl Rng,
    planet: &Body,
    orbital_radius_au: f64,
    count: usize,
) -> Vec<f64> {
    // how much a gas giants' moons add up to its mass, (Uranus, Saturn), (Canup and Ward 2006)
    const GIANT_SHARE: (f64, f64) = (1.0e-4, 2.5e-4);
    // how often a planet with ground has a moon at least half as eavy as the Moon from giant impacts (Elser et al. 2011)
    const IMPACT_CHANCE: f64 = 1.0 / 12.0;
    const MOON_SHARE: f64 = 0.0123;
    const DWARF_CHANCE: f64 = 7.0 / 8.0;
    const DWARF_SHARE: (f64, f64) = (1e-3, 0.15);

    if has_envelope(planet.body_radius, orbital_radius_au) {
        // give gas giants moons based on their mass
        let total = planet.mass() * rng.gen_range(GIANT_SHARE.0.ln()..GIANT_SHARE.1.ln()).exp();
        let weights: Vec<f64> = (0..count).map(|_| rng.sample(Exp1)).collect();
        let sum: f64 = weights.iter().sum();
        weights.iter().map(|weight| total * weight / sum).collect()
    } else if planet.category == Category::Dwarf && orbital_radius_au > ICE_LINE_AU {
        // impacts far out leave most big dwarfs with one moon, like Charon around Pluto
        if count > 0 && rng.gen_bool(DWARF_CHANCE) {
            vec![planet.mass() * rng.gen_range(DWARF_SHARE.0.ln()..DWARF_SHARE.1.ln()).exp()]
        } else {
            vec![]
        }
    } else if count > 0 && rng.gen_bool(IMPACT_CHANCE) {
        // impacts give moons near the share of the Moon, some lighter and some heavier
        vec![planet.mass() * MOON_SHARE * rng.gen_range(0.5f64.ln()..2.0f64.ln()).exp()]
    } else {
        // no moons for you!
        vec![]
    }
}

fn generate_moon(rng: &mut impl Rng, dist_from_sun: f64, mass: f64, ice_retention: f64) -> Body {
    let guess = (mass * EARTH_DENSITY_G_CM3 / 1.9).cbrt();
    let mut moon = generate_planet(
        rng,
        dist_from_sun,
        Size::Radius(guess),
        None,
        None,
        ice_retention,
    );

    // iterate a couple times to get a more accurate density
    // (newton method?!)
    for _ in 0..3 {
        let radius = moon.body_radius * (mass / moon.mass()).cbrt();
        moon = generate_planet(
            rng,
            dist_from_sun,
            Size::Radius(radius),
            Some(moon.core_mass_fraction),
            None,
            ice_retention,
        );
    }
    moon
}

fn max_moons(body_radius: f64) -> usize {
    ((8.0 * (1.0 - (-body_radius / 5.0).exp())).round() as usize).clamp(1, 5)
}

fn has_planet(planets: &[BodySystem], categories: &[Category], thresh: usize) -> bool {
    let count = planets
        .iter()
        .filter(|p| categories.contains(&p.planet.0.category))
        .count();
    count >= thresh
}

/// Make smaller planets a bit more eccentric
fn sample_eccentricity(rng: &mut impl Rng, body_radius: f64) -> f64 {
    let max_e = 0.20 / (0.5 + body_radius).powf(0.35);
    max_e * rng.gen::<f64>().powf(1.5)
}

fn sample_rotation_period_hours(
    rng: &mut impl Rng,
    body_radius: f64,
    density: f64,
    envelope: bool,
) -> f64 {
    fn lerp(a: f64, b: f64, t: f64) -> f64 {
        a + (b - a) * t
    }

    // giants spin way fasters
    if envelope {
        const GIANT_SPIN: (f64, f64) = (0.15, 0.4);
        let breakup_rate = (G * density / EARTH_DENSITY_G_CM3).sqrt();
        let share = rng.gen_range(GIANT_SPIN.0.ln()..GIANT_SPIN.1.ln()).exp();
        return TAU * HOURS_PER_YEAR / (share * breakup_rate);
    }

    // Make it so bigger bodies have a faster rotation
    let r = body_radius.clamp(0.1, 15.0);
    let max_hours = lerp(200.0, 15.0, ((r - 1.0) / 14.0).clamp(0.0, 1.0));

    let min = 5.0_f64.ln();
    let max = max_hours.ln();

    rng.gen_range(min..max).exp()
}

fn spin_after_tides(
    rng: &mut impl Rng,
    planet: &Body,
    orbital_radius_au: f64,
    eccentricity: f64,
) -> f64 {
    const AGE_YEARS: f64 = 4.6e9; // sure why not
    const ROCKY_TIDE: f64 = 0.183 / 99.5;
    const GIANT_TIDE: f64 = 1.1e-5;
    const INERTIA: f64 = 0.33;
    const ALWAYS_CAUGHT_ECC: f64 = 0.2;

    let envelope = has_envelope(planet.body_radius, orbital_radius_au);
    let tide = if envelope { GIANT_TIDE } else { ROCKY_TIDE };
    let a = orbital_radius_au * EARTH_RADII_PER_AU;
    // the tides of the star take spin away at a steady rate (Gladman et al. 1996)
    let slowing = 3.0 * tide * SUN_MU.powi(2) * planet.body_radius.powi(3)
        / (INERTIA * planet.mu * a.powi(6));
    let orbit_rate = (SUN_MU / a.powi(3)).sqrt();

    let caught = !envelope && rng.gen::<f64>() < eccentricity / ALWAYS_CAUGHT_ECC;
    let locked_rate = if caught { 1.5 } else { 1.0 } * orbit_rate;
    let spin_rate = (planet.spin_rate() - slowing * AGE_YEARS).max(locked_rate);
    TAU * HOURS_PER_YEAR / spin_rate
}

fn sample_core_mass_fraction(rng: &mut impl Rng, orbital_radius_au: f64) -> f64 {
    core_mass_fraction(orbital_radius_au, rng.gen_range(-CORE_SPREAD..CORE_SPREAD))
}

fn core_mass_fraction(orbital_radius_au: f64, variation: f64) -> f64 {
    let base = 0.85 * (0.40f64).powf(orbital_radius_au);
    (base + variation).clamp(0.05, 0.7)
}

fn estimate_density(category: Category, body_radius: f64, f_iron: f64, f_ice: f64) -> f64 {
    // the density that ice gets squeezed from III to VI
    const DEEP_ICE_G_CM3: f64 = 1.2;
    const GANYMEDE_RADIUS: f64 = 0.413;

    let f_rock = 1.0 - f_iron - f_ice;

    let ice = DENSITY_ICE_G_CM3
        + (DEEP_ICE_G_CM3 - DENSITY_ICE_G_CM3) * (body_radius / GANYMEDE_RADIUS).min(1.0).powi(2);
    let base = mix_density(f_iron, f_rock, f_ice, ice);

    match category {
        Category::Dwarf => {
            // radius at which rubble starts compacting
            const R_COMPACT: f64 = 0.047;
            let porosity = 0.25 * (1.0 - (body_radius / R_COMPACT).min(1.0));
            base * (1.0 - porosity)
        }
        Category::EarthLike | Category::SubEarth | Category::SuperEarth => {
            // how much wider a planet half water and half rock is than a straight up rocky of the same mass (Zeng et al 2019)
            const HALF_ICE_SWELL: f64 = 1.24;
            let rock = 1.07 - 0.21 * f_iron / (1.0 - f_ice);
            let scale = rock * (1.0 + (HALF_ICE_SWELL - 1.0) * f_ice / 0.5);
            let squeezed = EARTH_DENSITY_G_CM3 * body_radius.powf(0.7) / scale.powf(3.7);
            // squeezing makes the body heavier
            base.max(squeezed)
        }
        Category::MiniNeptune => (3.0 - 0.81 * (body_radius - 1.9)).max(0.5),
        Category::GasGiant | Category::Star => {
            unreachable!("a giant gets its density from its mass")
        }
    }
}

fn sample_ice_fraction(dist_from_sun: f64, body_radius: f64) -> f64 {
    const DELIVERED_WATER: f64 = 2e-4; // from comets n stuff

    if dist_from_sun <= ICE_LINE_AU {
        return DELIVERED_WATER;
    }

    // Ramps in over a few AU past the line
    let cold = ((dist_from_sun - ICE_LINE_AU) / 2.0).clamp(0.0, 1.0);

    // Small bodies are icier, larger are rockier
    let small = (1.0 / (1.0 + body_radius)).sqrt();

    (0.42 * cold * small).max(DELIVERED_WATER)
}

/// Tidal heating strips volatiles from moons close to the primary
fn tidal_ice_retention(moon_a: f64, roche_limit: f64) -> f64 {
    let x = (moon_a / roche_limit / 8.0).clamp(0.0, 1.0);
    x * x
}

fn sample_dipole(rng: &mut impl Rng, body_radius: f64) -> Dipole {
    // from Neptune at 14 uT to Jupiter at 417 uT at cloud tops (Connerney 2007)
    const GIANT_TESLA: (f64, f64) = (1e-5, 5e-4);
    const ROCKY_TESLA: (f64, f64) = (1e-5, 1e-4);
    const MOST_TILT_DEG: f64 = 60.0;

    let (low, high) = if body_radius > 1.9 {
        GIANT_TESLA
    } else {
        ROCKY_TESLA
    };
    Dipole {
        surface_tesla: rng.gen_range(low.ln()..high.ln()).exp(),
        tilt: rng.gen_range(0.0..MOST_TILT_DEG).to_radians(),
    }
}

fn has_magnetic_field(
    body_radius: f64,
    core_mass_fraction: f64,
    rotation_period_hours: f64,
) -> bool {
    if body_radius > 1.9 {
        // gas giants always have magnetic fields
        return true;
    }
    // rocky planets need a molten core to convect
    body_radius > 0.7 && core_mass_fraction > 0.25 && rotation_period_hours < 100.0
}

/// Tells whether a body that has no dynamo now had one while its core was young and hot
fn had_early_dynamo(body_radius: f64, dist_from_sun: f64) -> bool {
    // anything larger than this has a dynamo at one point in its developmental history
    const VESTA_RADIUS: f64 = 0.041;
    body_radius > VESTA_RADIUS && !has_envelope(body_radius, dist_from_sun)
}

fn sample_size(
    rng: &mut impl Rng,
    orbital_radius_au: f64,
    neighbor: Option<f64>,
    allowed: &dyn Fn(&Size) -> bool,
) -> Size {
    const CHOICES: usize = 6;
    // past here and the proto disk didn't have enough material to form planets bigger than Mars (Hansen 2009)
    const PULL_AU: f64 = 1.0;

    match neighbor {
        // planets close in are about the same as their neighbors (Weiss et al. 2018)
        Some(neighbor) if orbital_radius_au < PULL_AU => {
            let gap = |size: &Size| (size.radius() / neighbor).ln().abs();
            (0..CHOICES)
                .map(|_| draw_size(rng, orbital_radius_au, allowed))
                .min_by(|a, b| gap(a).total_cmp(&gap(b)))
                .expect("there is at least one choice")
        }

        _ => draw_size(rng, orbital_radius_au, allowed),
    }
}

fn draw_size(rng: &mut impl Rng, orbital_radius_au: f64, allowed: &dyn Fn(&Size) -> bool) -> Size {
    let inner = orbital_radius_au < ICE_LINE_AU;
    let weights = PLANET_SIZES
        .iter()
        .map(|bin| if inner { bin.weight.0 } else { bin.weight.1 });
    let bins = WeightedIndex::new(weights).expect("some kind of planet has a weight");
    loop {
        let bin = &PLANET_SIZES[bins.sample(rng)];
        let size = match bin.radii {
            Some((low, high)) => Size::Radius((rng.gen_range(low.ln()..high.ln())).exp()),
            None => Size::GiantMass(sample_giant_mass(rng)),
        };
        if allowed(&size) {
            return size;
        }
    }
}

fn sample_giant_mass(rng: &mut impl Rng) -> f64 {
    const HEAVIEST: f64 = 13.0 * JUPITER.0;
    const SLOPE: f64 = -0.3; // how fast giants get fewer at each step in the log of the mass (Cumming et al. 2008)
    let (light, heavy) = (NEPTUNE.0.powf(SLOPE), HEAVIEST.powf(SLOPE));
    (light + rng.gen::<f64>() * (heavy - light)).powf(1.0 / SLOPE)
}

fn giant_radius(mass: f64) -> f64 {
    let between = |(m0, r0): (f64, f64), (m1, r1): (f64, f64)| {
        r0 * (mass / m0).powf((r1 / r0).ln() / (m1 / m0).ln())
    };
    if mass < SATURN.0 {
        between(NEPTUNE, SATURN)
    } else if mass < JUPITER.0 {
        between(SATURN, JUPITER)
    } else {
        // more mass just gets squeezed, they don't get bigger (Fortney et al. 2007)
        JUPITER.1
    }
}

fn calculate_bare_temperature(orbital_radius_au: f64) -> f64 {
    278.6 * ((1.0 - 0.3) / (orbital_radius_au.powf(2.0))).powf(0.25)
}

fn sample_atmos_pressure(
    rng: &mut impl Rng,
    magnetic_field: bool,
    body_radius: f64,
    density: f64,
    t_eq: f64,
    orbital_radius_au: f64,
) -> f64 {
    let choices = atmos_classes(
        magnetic_field,
        body_radius,
        density,
        t_eq,
        orbital_radius_au,
    );
    let (class, _) = choices.choose_weighted(&mut *rng, |(_, w)| *w).unwrap();
    10f64.powf(rng.gen_range(class.log_bar()))
}

fn atmos_classes(
    magnetic_field: bool,
    body_radius: f64,
    density: f64,
    t_eq: f64,
    orbital_radius_au: f64,
) -> [(AtmosClass, f64); 4] {
    if t_eq < 80.0 {
        // Nothing's really gaseous down here
        return [
            (AtmosClass::Airless, 1.0),
            (AtmosClass::Thin, 0.0),
            (AtmosClass::Temperate, 0.0),
            (AtmosClass::Runaway, 0.0),
        ];
    }

    // Retention score, normalized so earth ~ 1
    let t_rel = orbital_radius_au.powf(-0.5);
    let retention = (density / 5.51) * body_radius * body_radius / t_rel;

    let mag = if magnetic_field { 1.5 } else { 1.0 };
    let hot = t_eq > 400.0;

    [
        (AtmosClass::Airless, (1.0 / retention * mag).min(20.0)),
        (AtmosClass::Thin, 1.0),
        (AtmosClass::Temperate, retention * mag),
        (AtmosClass::Runaway, if hot { retention * 2.0 } else { 0.0 }),
    ]
}

fn apply_greenhouse(t_eq: f64, atmos_pressure: f64) -> f64 {
    t_eq * greenhouse_factor(atmos_pressure)
}

fn compute_spacing(rng: &mut impl Rng, orbital_radius_au: f64, mass: f64) -> f64 {
    const INNER_PERIOD_RATIO: (f64, f64) = (1.5, 3.5);
    const OUTER_PERIOD_RATIO: (f64, f64) = (2.0, 3.0);
    const FEWEST_HILL_RADII: f64 = 8.0;

    let (low, high) = if orbital_radius_au < ICE_LINE_AU {
        INNER_PERIOD_RATIO
    } else {
        OUTER_PERIOD_RATIO
    };

    let period_ratio = rng.gen_range(low.ln()..high.ln()).exp();
    let hill = (mass / (3.0 * EARTH_MASSES_PER_SUN_MASS)).cbrt();
    assert!(
        FEWEST_HILL_RADII * hill < 2.0,
        "no planet is heavy enough to clear the rest of the system"
    );

    let closest = (2.0 + FEWEST_HILL_RADII * hill) / (2.0 - FEWEST_HILL_RADII * hill);
    orbital_radius_au * (period_ratio.powf(2.0 / 3.0).max(closest) - 1.0)
}

/// if the planet is covered in gas
fn has_envelope(radius: f64, orbital_radius_au: f64) -> bool {
    // only planets bigger than this close in keep their hydrogen (Fulton et al. 2017)
    const ROCKY: f64 = 1.9;
    // half ice and half rock this big weighs about ten earths, enough to pull in gas (Leger et al. 2004, Pollack et al. 1996)
    const ICY: f64 = 2.3;

    radius
        >= if orbital_radius_au < ICE_LINE_AU {
            ROCKY
        } else {
            ICY
        }
}

fn categorize_planet(radius: f64, envelope: bool) -> Category {
    if envelope {
        return if radius < 4.0 {
            Category::MiniNeptune
        } else {
            Category::GasGiant
        };
    }

    match radius {
        (0.0..0.3) => Category::Dwarf,
        (0.3..0.8) => Category::SubEarth,
        (0.8..1.5) => Category::EarthLike,
        _ => Category::SuperEarth,
    }
}

/// Get the bulk density of a body based on its composition
fn mix_density(f_iron: f64, f_rock: f64, f_ice: f64, ice_density: f64) -> f64 {
    // squeeze ice
    1.0 / (f_iron / DENSITY_IRON_G_CM3 + f_rock / DENSITY_ROCK_G_CM3 + f_ice / ice_density)
}

#[cfg(test)]
mod tests {
    use crate::sim::{
        atmosphere::{Atmosphere, Gas},
        bodies::TileMap,
        geomes::placement::{assign, candidates},
    };

    use super::*;

    fn planet_at(au: f64, ice_retention: f64) -> Body {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        generate_planet(&mut rng, au, Size::Radius(0.5), None, None, ice_retention)
    }

    #[test]
    fn the_inner_planets_keep_only_a_trace_of_water() {
        let volatiles = planet_at(1.0, 1.0).volatiles;
        assert!(volatiles > 0.0 && volatiles < 0.001);
    }

    #[test]
    fn tidal_heating_dries_a_moon_and_leaves_more_room_for_metal() {
        let icy = planet_at(10.0, 1.0);
        let dry = planet_at(10.0, 0.0);
        assert!(icy.volatiles > 0.0);
        assert_eq!(dry.volatiles, 0.0);
        assert!(icy.crustal_metals < dry.crustal_metals);
    }

    /// Gets the sizes of many planets at `au`, each next to an inner `neighbor`
    fn sizes(au: f64, neighbor: Option<f64>) -> Vec<Size> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        (0..20_000)
            .map(|_| sample_size(&mut rng, au, neighbor, &|_| true))
            .collect()
    }

    /// Gets the share of `sizes` with a radius in `low..high`, for each step in the log of the radius
    fn per_log_radius(sizes: &[Size], low: f64, high: f64) -> f64 {
        let inside = sizes
            .iter()
            .filter(|size| (low..high).contains(&size.radius()))
            .count();
        inside as f64 / sizes.len() as f64 / (high / low).ln()
    }

    fn giant_share(sizes: &[Size]) -> f64 {
        let giants = sizes
            .iter()
            .filter(|size| matches!(size, Size::GiantMass(_)))
            .count();
        giants as f64 / sizes.len() as f64
    }

    #[test]
    fn giants_are_rare_close_in_but_common_past_the_ice_line() {
        // next to an Earth, like most planets close in
        assert!(giant_share(&sizes(0.5, Some(1.0))) < 0.05);
        assert!(giant_share(&sizes(10.0, Some(1.0))) > 0.4);
    }

    #[test]
    fn close_in_planets_lean_toward_the_size_of_their_neighbor() {
        let mean_log_radius = |neighbor| {
            let sizes = sizes(0.5, Some(neighbor));
            sizes.iter().map(|size| size.radius().ln()).sum::<f64>() / sizes.len() as f64
        };
        assert!(mean_log_radius(2.5) > mean_log_radius(0.5) + 0.3);
    }

    #[test]
    fn about_half_of_giants_are_lighter_than_saturn() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(2);
        let masses: Vec<f64> = (0..20_000).map(|_| sample_giant_mass(&mut rng)).collect();
        let light = masses.iter().filter(|&&mass| mass < SATURN.0).count();
        assert!((0.45..0.55).contains(&(light as f64 / masses.len() as f64)));
        assert!(masses
            .iter()
            .all(|&mass| (NEPTUNE.0..=13.0 * JUPITER.0).contains(&mass)));
    }

    #[test]
    fn the_giants_of_the_sun_get_their_own_radii_and_heavier_ones_stay_the_size_of_jupiter() {
        for (mass, radius) in [NEPTUNE, SATURN, JUPITER] {
            assert!((giant_radius(mass) - radius).abs() < 1e-9);
        }
        assert_eq!(giant_radius(10.0 * JUPITER.0), JUPITER.1);
    }

    #[test]
    fn a_giant_keeps_the_mass_that_it_was_drawn_with() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let neptune = generate_planet(&mut rng, 30.0, Size::GiantMass(NEPTUNE.0), None, None, 1.0);
        assert!((neptune.mass() / NEPTUNE.0 - 1.0).abs() < 1e-6);
        // Neptune is 1.64 g/cm^3
        assert!((1.6..1.7).contains(&neptune.density));
    }

    /// Gets the planets of many systems
    fn many_planets() -> Vec<Body> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(4);
        (0..300)
            .flat_map(|_| generate_system(&mut rng).0)
            .map(|system| system.planet.0)
            .collect()
    }

    fn breathes_hydrogen(planet: &Body) -> bool {
        Atmosphere::of(planet).is_some_and(|air| air.fraction(Gas::Hydrogen) > 0.0)
    }

    #[test]
    fn planets_too_big_for_ice_and_rock_are_wrapped_in_hydrogen() {
        assert!(!has_envelope(1.8, 0.5));
        assert!(has_envelope(2.0, 0.5));
        // past the ice line, ice makes planets bigger without gas
        assert!(!has_envelope(2.0, 10.0));
        assert!(has_envelope(2.5, 10.0));
    }

    #[test]
    fn every_giant_is_gaseous_under_the_air_of_a_giant() {
        for planet in many_planets().iter().filter(|planet| planet.is_giant()) {
            assert!(planet.gaseous() && breathes_hydrogen(planet));
        }
    }

    #[test]
    fn no_planet_has_both_ground_and_the_air_of_a_giant() {
        for planet in many_planets() {
            assert!(!(planet.tile_class().is_some() && breathes_hydrogen(&planet)));
        }
    }

    #[test]
    fn a_planet_past_the_ice_line_too_light_to_pull_in_gas_is_a_ball_of_ice_and_rock() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let ice_world = generate_planet(&mut rng, 10.0, Size::Radius(2.0), None, None, 1.0);
        assert_eq!(ice_world.category, Category::SuperEarth);
        assert!(!breathes_hydrogen(&ice_world));
        assert!(ice_world.volatiles > 0.2);
        // an ocean planet twice the size of Earth weighs about six Earths (Leger et al. 2004)
        assert!((4.0..8.0).contains(&ice_world.mass()));
    }

    /// Gets how long a planet at `au` takes to go around the star once, in hours
    fn orbit_hours(au: f64) -> f64 {
        TAU * HOURS_PER_YEAR / (SUN_MU / (au * EARTH_RADII_PER_AU).powi(3)).sqrt()
    }

    /// Gets a planet of `size` at `au` that formed spinning once in `hours`
    fn spinning_planet(au: f64, size: Size, hours: f64) -> Body {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        generate_planet(&mut rng, au, size, None, Some(hours), 1.0)
    }

    #[test]
    fn a_planet_as_close_as_mercury_ends_up_locked_to_its_orbit() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let mercury = spinning_planet(0.387, Size::Radius(0.383), 8.0);
        let spin = spin_after_tides(&mut rng, &mercury, 0.387, 0.0);
        assert!((spin / orbit_hours(0.387) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn mercury_on_its_eccentric_orbit_is_caught_at_three_spins_for_every_two_orbits() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let mercury = spinning_planet(0.387, Size::Radius(0.383), 8.0);
        let spin = spin_after_tides(&mut rng, &mercury, 0.387, 0.2056);
        // Mercury spins once in 1408 hours and goes around once in 2112
        assert!((spin / orbit_hours(0.387) - 2.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn the_sun_barely_slows_the_spin_of_earth() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let earth = spinning_planet(1.0, Size::Radius(1.0), 24.0);
        let spin = spin_after_tides(&mut rng, &earth, 1.0, 0.0167);
        assert!((24.0..26.0).contains(&spin));
    }

    #[test]
    fn a_hot_jupiter_is_locked_but_never_caught_at_three_spins_for_every_two_orbits() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let hot = spinning_planet(0.05, Size::GiantMass(JUPITER.0), 10.0);
        let spin = spin_after_tides(&mut rng, &hot, 0.05, 0.3);
        assert!((spin / orbit_hours(0.05) - 1.0).abs() < 1e-9);
        let cold = spinning_planet(1.0, Size::GiantMass(JUPITER.0), 10.0);
        assert!(spin_after_tides(&mut rng, &cold, 1.0, 0.0) < 10.1);
    }

    /// Gets many systems of planets and their moons
    fn many_systems() -> Vec<BodySystem> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(5);
        (0..300).flat_map(|_| generate_system(&mut rng).0).collect()
    }

    #[test]
    fn every_moon_goes_around_slower_than_its_planet_spins() {
        for system in many_systems() {
            for (moon, _) in &system.moons {
                assert!(moon.rotation_period_hours > system.planet.0.rotation_period_hours);
            }
        }
    }

    #[test]
    fn the_moons_of_a_giant_add_up_to_about_a_ten_thousandth_of_its_mass() {
        for system in many_systems() {
            let planet = system.planet.0;
            if !planet.is_giant() || system.moons.is_empty() {
                continue;
            }
            let moons: f64 = system.moons.iter().map(|(moon, _)| moon.mass()).sum();
            assert!((0.9e-4..2.8e-4).contains(&(moons / planet.mass())));
        }
    }

    #[test]
    fn about_one_planet_with_ground_in_twelve_has_a_moon_about_as_heavy_for_it_as_the_moon() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(6);
        let earth = spinning_planet(1.0, Size::Radius(1.0), 24.0);
        let moons: Vec<Vec<f64>> = (0..12_000)
            .map(|_| moon_masses(&mut rng, &earth, 1.0, 3))
            .collect();
        let with_moon = moons.iter().filter(|masses| !masses.is_empty()).count();
        assert!((0.07..0.1).contains(&(with_moon as f64 / moons.len() as f64)));
        assert!(moons.iter().all(|masses| masses.len() <= 1));
        for mass in moons.iter().flatten() {
            assert!((0.006..0.025).contains(&(mass / earth.mass())));
        }
    }

    #[test]
    fn a_moon_gets_the_mass_it_was_drawn_with_whether_it_keeps_its_ice_or_not() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        // Ganymede
        for ice_retention in [1.0, 0.0] {
            let moon = generate_moon(&mut rng, 5.2, 0.0248, ice_retention);
            assert!((moon.mass() / 0.0248 - 1.0).abs() < 0.03);
        }
    }

    #[test]
    fn neighboring_orbits_never_cross() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(10);
        for _ in 0..300 {
            let (planets, _) = generate_system(&mut rng);
            for pair in planets.windows(2) {
                let (farthest, _) = pair[0].planet.1.apsides(SUN_MU);
                let (_, nearest) = pair[1].planet.1.apsides(SUN_MU);
                assert!(farthest.expect("planets stay bound to the star") < nearest);
            }
        }
    }

    #[test]
    fn planets_past_one_au_ignore_their_neighbor() {
        let radii = |neighbor| {
            sizes(1.5, Some(neighbor))
                .iter()
                .map(|size| size.radius())
                .collect::<Vec<_>>()
        };
        assert_eq!(radii(0.5), radii(3.0));
    }

    #[test]
    fn mars_sized_planets_outnumber_earths_between_one_au_and_the_ice_line() {
        let sizes = sizes(1.5, None);
        let share = |low, high| {
            sizes
                .iter()
                .filter(|size| (low..high).contains(&size.radius()))
                .count()
        };
        assert!(share(0.3, 0.8) > share(0.8, 1.5));
    }

    #[test]
    fn most_dwarfs_past_the_ice_line_have_one_light_moon() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(11);
        let (mut dwarfs, mut with_moon) = (0, 0);
        for _ in 0..1000 {
            let (planets, _) = generate_system(&mut rng);
            for system in &planets {
                let (dwarf, orbit) = &system.planet;
                if dwarf.category != Category::Dwarf
                    || orbit.semi_major_axis(SUN_MU) < ICE_LINE_AU * EARTH_RADII_PER_AU
                {
                    continue;
                }
                dwarfs += 1;
                with_moon += !system.moons.is_empty() as usize;
                assert!(system.moons.len() <= 1);
                assert!(system
                    .moons
                    .iter()
                    .all(|(moon, _)| moon.mass() < 0.16 * dwarf.mass()));
            }
        }
        assert!((0.8..0.95).contains(&(with_moon as f64 / dwarfs as f64)));
    }

    #[test]
    fn rocky_and_icy_bodies_get_the_densities_of_earth_mars_and_callisto() {
        let density = |radius: f64, core: f64, ice: f64| {
            estimate_density(
                categorize_planet(radius, false),
                radius,
                core * (1.0 - ice),
                ice,
            )
        };
        for (radius, core, ice, real) in [
            (1.0, 0.325, 0.0, 5.51),
            (0.532, 0.24, 0.0, 3.93),
            (0.378, 0.05, 0.45, 1.83),
        ] {
            assert!((density(radius, core, ice) / real - 1.0).abs() < 0.05);
        }
    }

    #[test]
    fn a_planet_half_ice_weighs_what_zeng_finds() {
        let (radius, ice) = (1.502, 0.5);
        let density = estimate_density(Category::SuperEarth, radius, 0.325 * (1.0 - ice), ice);
        let mass = density / EARTH_DENSITY_G_CM3 * radius.powi(3);
        assert!((mass / 2.0 - 1.0).abs() < 0.05);
    }

    #[test]
    fn a_system_has_four_gas_planets_far_out_and_one_earth_at_most() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(12);
        for _ in 0..500 {
            let (planets, _) = generate_system(&mut rng);
            let count = |categories: &[Category]| {
                planets
                    .iter()
                    .filter(|system| categories.contains(&system.planet.0.category))
                    .count()
            };
            assert!(count(&[Category::MiniNeptune, Category::GasGiant]) <= GAS_PLANETS);
            assert!(count(&[Category::EarthLike, Category::SuperEarth]) <= EARTHS);
            for system in &planets {
                let au = system.planet.1.semi_major_axis(SUN_MU) / EARTH_RADII_PER_AU;
                assert!(au > ICE_LINE_AU || !system.planet.0.gaseous());
            }
        }
    }

    #[test]
    fn a_jupiter_spins_in_about_ten_hours() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(13);
        let mut days: Vec<f64> = (0..2000)
            .map(|_| {
                generate_planet(&mut rng, 5.2, Size::GiantMass(JUPITER.0), None, None, 1.0)
                    .rotation_period_hours
            })
            .collect();
        days.sort_by(f64::total_cmp);
        assert!((7.0..14.0).contains(&days[days.len() / 2]));
    }

    #[test]
    fn every_field_comes_from_the_spin_that_the_tides_leave() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        for _ in 0..100 {
            let (planets, _) = generate_system(&mut rng);
            for system in &planets {
                let bodies = std::iter::once(&system.planet).chain(&system.moons);
                for (body, _) in bodies {
                    let dynamo = has_magnetic_field(
                        body.body_radius,
                        body.core_mass_fraction,
                        body.rotation_period_hours,
                    );
                    assert_eq!(body.magnetic_field.is_some(), dynamo);
                }
            }
        }
    }

    #[test]
    fn fields_are_as_strong_and_as_tilted_as_those_of_the_planets_of_the_sun() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        for _ in 0..100 {
            let jupiter = sample_dipole(&mut rng, 11.0);
            assert!((1e-5..5e-4).contains(&jupiter.surface_tesla));
            assert!((0.0..60f64.to_radians()).contains(&jupiter.tilt));
            let earth = sample_dipole(&mut rng, 1.0);
            assert!((1e-5..1e-4).contains(&earth.surface_tesla));
        }
    }

    #[test]
    fn every_stack_that_a_body_gets_is_one_its_sensors_weigh() {
        let tile_map = TileMap::new(crate::render::icosphere::generate(2).tile_tris);
        let mut rng = rand::rngs::StdRng::seed_from_u64(13);
        for _ in 0..50 {
            let (planets, _) = generate_system(&mut rng);
            for system in &planets {
                let bodies = std::iter::once(&system.planet).chain(&system.moons);
                for ((body, _), seen) in bodies.zip(&system.seen) {
                    if body.tile_class().is_none() {
                        continue;
                    }
                    let candidates = candidates(&lookalikes(seen), &tile_map);
                    for stack in assign(body, &tile_map, &mut rng).0 {
                        assert!(candidates.contains(&stack), "{stack:?} on {body:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_lookalikes_of_a_body_are_built_from_every_core_and_air_it_could_have() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(14);
        let mut earth = generate_planet(&mut rng, 1.0, Size::Radius(1.0), None, None, 1.0);
        set_spin(&mut rng, &mut earth, 1.0, 24.0);
        let bodies = lookalikes(&Seen::of(&earth, 1.0, 1.0));
        let span = |field: fn(&Body) -> f64| {
            let values = bodies.iter().map(field);
            let low = values.clone().fold(f64::INFINITY, f64::min);
            (low, values.fold(f64::NEG_INFINITY, f64::max))
        };
        // the core strays 0.05 either way from what 1 AU gives
        let base = core_mass_fraction(1.0, 0.0);
        assert_eq!(span(|b| b.core_mass_fraction), (base - 0.05, base + 0.05));
        // from airless up to the thickest temperate air
        assert_eq!(span(|b| b.atmos_pressure.log10().round()), (-8.0, 1.0));
        assert!(bodies
            .iter()
            .all(|b| b.body_radius == 1.0 && b.rotation_period_hours == 24.0));
        assert!(bodies.iter().any(|b| b.habitable()));
    }
}
