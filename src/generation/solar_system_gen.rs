use std::f64::consts::{PI, TAU};

use rand::{seq::SliceRandom, Rng, SeedableRng};
use rand_distr::{Distribution, Exp1, WeightedIndex};

use crate::{
    astro::{
        epoch::EphemerisTime,
        state::State,
        units::{EARTH_MASSES_PER_SUN_MASS, EARTH_RADII_PER_AU, G, HOURS_PER_YEAR, SUN_MU},
    },
    sim::bodies::{greenhouse_factor, Body, Category},
};

const DENSITY_IRON_G_CM3: f64 = 7.8;
const DENSITY_ROCK_G_CM3: f64 = 3.5;
const DENSITY_ICE_G_CM3: f64 = 0.92;

const EARTH_DENSITY_G_CM3: f64 = 5.51;

const BULK_IRON: f64 = 0.35; // rocky bodies are about a third iron overall

const ICE_LINE_AU: f64 = 2.0; // for a sun-like star, which we assume

// the (mass, radius) of key planets, relative to earth
const NEPTUNE: (f64, f64) = (17.15, 3.86);
const SATURN: (f64, f64) = (95.16, 9.14);
const JUPITER: (f64, f64) = (317.8, 10.97);

/// the pressure that hydrogen around a sub-neptune meets its rock (Young et al 2004)
const ENVELOPE_BAR: f64 = 1e4;

pub struct BodySystem {
    pub(crate) planet: (Body, State),
    pub(crate) moons: Vec<(Body, State)>,
}

enum AtmosClass {
    Airless,
    Thin,
    Temperate,
    Runaway,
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
        weight: (2.0, 6.0),
    },
    // Mercury to Mars
    SizeBin {
        radii: Some((0.3, 0.8)),
        weight: (14.0, 5.0),
    },
    // Earths and super-Earths, the first of the two peaks close in (Fulton et al. 2017)
    SizeBin {
        radii: Some((0.8, 1.5)),
        weight: (14.0, 3.0),
    },
    // starlight strips the air from planets this size, so few are left close in (Fulton et al. 2017)
    SizeBin {
        radii: Some((1.5, 1.9)),
        weight: (2.5, 1.0),
    },
    // sub-Neptunes, the second peak
    SizeBin {
        radii: Some((1.9, 3.0)),
        weight: (10.0, 3.0),
    },
    // few planets close in are bigger than three Earths (Kite et al. 2019)
    SizeBin {
        radii: Some((3.0, 4.0)),
        weight: (1.5, 2.0),
    },
    // giants, common past the ice line like those of the Sun, and rare close in once neighbours pull the sizes (Cumming et al. 2008)
    SizeBin {
        radii: None,
        weight: (6.0, 20.0),
    },
];

pub fn generate() -> (Vec<BodySystem>, usize) {
    let mut rng = rand::rngs::StdRng::from_entropy();

    loop {
        let (planets, starter) = generate_system(&mut rng);
        let Some(starter) = starter else { continue };

        if !has_planet(&planets, &[Category::SubEarth, Category::EarthLike], 1) {
            continue;
        }
        if !has_planet(&planets, &[Category::MiniNeptune, Category::GasGiant], 3) {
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
    while orbital_radius_au < 35.0 {
        let orbital_radius_earth_radii = orbital_radius_au * EARTH_RADII_PER_AU;
        let size = if (3.0..5.0).contains(&orbital_radius_au) && starter.is_none() {
            starter = Some(planets.len());
            Size::GiantMass(NEPTUNE.0)
        } else {
            let neighbor = planets.last().map(|inner| inner.planet.0.body_radius);
            sample_size(rng, orbital_radius_au, neighbor)
        };
        let mut planet = generate_planet(rng, orbital_radius_au, size, None, None, 1.0);
        let planet_inclination =
            (6.0f64 / (0.5 + planet.body_radius)).to_radians() * rng.gen::<f64>().powf(2.0);
        let planet_eccentricity = sample_eccentricity(rng, planet.body_radius);
        planet.rotation_period_hours =
            spin_after_tides(rng, &planet, orbital_radius_au, planet_eccentricity);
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

        let spacing = compute_spacing(rng, orbital_radius_au, planet.body_radius);
        orbital_radius_au += spacing;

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
            moon.rotation_period_hours =
                moon_initial_state.period(planet.mu).unwrap() * HOURS_PER_YEAR;
            moons.push((moon, moon_initial_state));
        }

        planets.push(BodySystem {
            planet: (planet, initial_state),
            moons,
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
    let body_radius = size.radius();
    let envelope = has_envelope(body_radius, dist_from_sun);
    let category = categorize_planet(body_radius, envelope);
    let core_mass_fraction =
        core_mass_fraction.unwrap_or(sample_core_mass_fraction(rng, dist_from_sun));
    let volatiles = sample_ice_fraction(dist_from_sun, body_radius) * ice_retention;
    let f_iron = core_mass_fraction * (1.0 - volatiles);
    // oxygen binds to iron in development and prevents it from sinking to the core
    let crustal_metals = (BULK_IRON - core_mass_fraction).max(0.0) * (1.0 - volatiles);
    let density = match size {
        Size::Radius(_) => estimate_density(category, body_radius, f_iron, volatiles),
        Size::GiantMass(mass) => EARTH_DENSITY_G_CM3 * mass / body_radius.powi(3),
    };
    let rotation_period_hours =
        rotation_period_hours.unwrap_or(sample_rotation_period_hours(rng, body_radius));
    let magnetic_field: bool =
        has_magnetic_field(body_radius, core_mass_fraction, rotation_period_hours);
    let t_eq = calculate_bare_temperature(dist_from_sun);
    let atmos_pressure: f64 = if envelope {
        ENVELOPE_BAR
    } else {
        sample_atmos_pressure(
            rng,
            magnetic_field,
            body_radius,
            density,
            t_eq,
            dist_from_sun,
        )
    };
    let temperature = apply_greenhouse(t_eq, atmos_pressure);

    pub fn mass(density: f64, body_radius: f64) -> f64 {
        (density / EARTH_DENSITY_G_CM3) * body_radius.powi(3)
    }
    let mu = G * mass(density, body_radius);

    Body {
        category,
        body_radius,
        rotation_period_hours,
        rotation_0: rng.gen_range(0.0..2.0 * PI),
        temperature,
        atmos_pressure,
        core_mass_fraction,
        volatiles,
        crustal_metals,
        tidal_heating: 1.0 - ice_retention, // tides boil off a moon's ice TODO: Real tidal heating drops off much faster than this
        magnetic_field,
        density,
        mu,
    }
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
    let mut orbit = rng.gen_range(2.0..4.0) * innermost;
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

    if has_envelope(planet.body_radius, orbital_radius_au) {
        // give gas giants moons based on their mass
        let total = planet.mass() * rng.gen_range(GIANT_SHARE.0.ln()..GIANT_SHARE.1.ln()).exp();
        let weights: Vec<f64> = (0..count).map(|_| rng.sample(Exp1)).collect();
        let sum: f64 = weights.iter().sum();
        weights.iter().map(|weight| total * weight / sum).collect()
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
    let first = generate_planet(
        rng,
        dist_from_sun,
        Size::Radius(guess),
        None,
        None,
        ice_retention,
    );
    let radius = guess * (mass / first.mass()).cbrt();
    generate_planet(
        rng,
        dist_from_sun,
        Size::Radius(radius),
        Some(first.core_mass_fraction),
        None,
        ice_retention,
    )
}

fn max_moons(body_radius: f64) -> usize {
    (8.0 * (1.0 - (-body_radius / 5.0).exp())).round() as usize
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

fn sample_rotation_period_hours(rng: &mut impl Rng, body_radius: f64) -> f64 {
    fn lerp(a: f64, b: f64, t: f64) -> f64 {
        a + (b - a) * t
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
    let base = 0.85 * (0.40f64).powf(orbital_radius_au);
    let variation = rng.gen_range(-0.05..0.05);
    (base + variation).clamp(0.05, 0.7)
}

fn estimate_density(category: Category, body_radius: f64, f_iron: f64, f_ice: f64) -> f64 {
    let f_rock = 1.0 - f_iron - f_ice;

    let base = mix_density(f_iron, f_rock, f_ice);

    match category {
        Category::Dwarf => {
            // radius at which rubble starts compacting
            const R_COMPACT: f64 = 0.047;
            let porosity = 0.25 * (1.0 - (body_radius / R_COMPACT).min(1.0));
            base * (1.0 - porosity)
        }
        Category::EarthLike | Category::SubEarth | Category::SuperEarth => {
            let compression = 1.0 + 0.3 * body_radius.powf(1.2);
            base * compression
        }
        Category::MiniNeptune => (3.0 - 0.81 * (body_radius - 1.9)).max(0.5),
        Category::GasGiant | Category::SuperGasGiant | Category::Star => {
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

fn sample_size(rng: &mut impl Rng, orbital_radius_au: f64, neighbor: Option<f64>) -> Size {
    const CHOICES: usize = 6;
    match neighbor {
        // planets close in are about the same as their neighbors (Weiss et al. 2018)
        Some(neighbor) if orbital_radius_au < ICE_LINE_AU => {
            let gap = |size: &Size| (size.radius() / neighbor).ln().abs();
            (0..CHOICES)
                .map(|_| draw_size(rng, orbital_radius_au))
                .min_by(|a, b| gap(a).total_cmp(&gap(b)))
                .expect("there is at least one choice")
        }

        _ => draw_size(rng, orbital_radius_au),
    }
}

fn draw_size(rng: &mut impl Rng, orbital_radius_au: f64) -> Size {
    let inner = orbital_radius_au < ICE_LINE_AU;
    let weights = PLANET_SIZES
        .iter()
        .map(|bin| if inner { bin.weight.0 } else { bin.weight.1 });
    let bin = &PLANET_SIZES[WeightedIndex::new(weights)
        .expect("every kind of planet has a weight")
        .sample(rng)];
    match bin.radii {
        Some((low, high)) => Size::Radius((rng.gen_range(low.ln()..high.ln())).exp()),

        None => Size::GiantMass(sample_giant_mass(rng)),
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
    if t_eq < 80.0 {
        // Nothing's really gaseous down here
        return 10f64.powf(rng.gen_range(-8.0..-4.0));
    }

    // Retention score, normalized so earth ~ 1
    let t_rel = orbital_radius_au.powf(-0.5);
    let retention = (density / 5.51) * body_radius * body_radius / t_rel;

    let mag = if magnetic_field { 1.5 } else { 1.0 };
    let hot = t_eq > 400.0;

    let choices = [
        (AtmosClass::Airless, (1.0 / retention * mag).min(20.0)),
        (AtmosClass::Thin, 1.0),
        (AtmosClass::Temperate, retention * mag),
        (AtmosClass::Runaway, if hot { retention * 2.0 } else { 0.0 }),
    ];

    let (class, _) = choices.choose_weighted(&mut *rng, |(_, w)| *w).unwrap();

    match class {
        AtmosClass::Airless => 10f64.powf(rng.gen_range(-8.0..-4.0)),
        AtmosClass::Thin => 10f64.powf(rng.gen_range(-3.0..-1.3)),
        AtmosClass::Temperate => 10f64.powf(rng.gen_range(-0.5..0.8)),
        AtmosClass::Runaway => 10f64.powf(rng.gen_range(1.0..2.0)),
    }
}

fn apply_greenhouse(t_eq: f64, atmos_pressure: f64) -> f64 {
    t_eq * greenhouse_factor(atmos_pressure)
}

fn compute_spacing(rng: &mut impl Rng, orbital_radius_au: f64, radius: f64) -> f64 {
    let base = rng.gen_range(0.4..1.4);
    let radius_boost = 1.0 + 0.1 * radius.powf(0.25);

    orbital_radius_au * base * radius_boost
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
fn mix_density(f_iron: f64, f_rock: f64, f_ice: f64) -> f64 {
    1.0 / (f_iron / DENSITY_IRON_G_CM3 + f_rock / DENSITY_ROCK_G_CM3 + f_ice / DENSITY_ICE_G_CM3)
}

#[cfg(test)]
mod tests {
    use crate::sim::atmosphere::{Atmosphere, Gas};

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

    /// Gets the sizes of many planets at `au`, each next to an inner `neighbour`
    fn sizes(au: f64, neighbour: Option<f64>) -> Vec<Size> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        (0..20_000)
            .map(|_| sample_size(&mut rng, au, neighbour))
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
    fn close_in_planets_are_scarce_between_the_super_earths_and_the_sub_neptunes() {
        let sizes = sizes(0.5, None);
        let valley = per_log_radius(&sizes, 1.5, 1.9);
        assert!(valley < 0.6 * per_log_radius(&sizes, 0.8, 1.5));
        assert!(valley < 0.6 * per_log_radius(&sizes, 1.9, 3.0));
    }

    #[test]
    fn close_in_planets_lean_toward_the_size_of_their_neighbour() {
        let mean_log_radius = |neighbour| {
            let sizes = sizes(0.5, Some(neighbour));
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
}
