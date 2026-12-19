use std::f64::consts::{PI, TAU};

use hecs::{Entity, World};
use num_complex::Complex64;

use crate::{
    astro::{
        state::State,
        units::{
            EARTH_RADII_PER_AU, HOURS_PER_YEAR, METERS_PER_EARTH_RADIUS, SECONDS_PER_DAY,
            SECONDS_PER_HOUR,
        },
    },
    sim::{
        bodies::{Body, Category, Dipole},
        hierarchy::ParentBody,
        minerals::GeomeRecipe,
    },
};

/// the permeability of free space, in T m/A
const MU_0: f64 = 4e-7 * PI;

/// A periodic, changing magnetic field
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutsideField {
    /// how far the field swings, in nT
    pub nanotesla: f64,
    /// how long one swing takes, in s
    pub period_s: f64,
}

impl OutsideField {
    /// Get the changing magnetic field experienced by a body in orbit
    pub fn around(world: &World, orbit: &State, parent: Entity) -> Self {
        let center = world.get::<&Body>(parent).expect("parents are bodies");
        if center.category == Category::Star {
            // a planet, use the solar wind
            return solar_wind(orbit.semi_major_axis(center.mu) / EARTH_RADII_PER_AU);
        }

        // a moon, the solar wind blows at the distance of the planet
        let planet_orbit = world.get::<&State>(parent).expect("planets have orbits");
        let star = world
            .get::<&ParentBody>(parent)
            .expect("planets orbit a star")
            .id;
        let star_mu = world.get::<&Body>(star).expect("stars are bodies").mu;
        let au = planet_orbit.semi_major_axis(star_mu) / EARTH_RADII_PER_AU;
        let moon_a = orbit.semi_major_axis(center.mu);

        match center.magnetic_field {
            Some(dipole) if moon_a < magnetopause(center.body_radius, dipole, au) => {
                let moon_hours = orbit.period(center.mu).expect("moons are bound") * HOURS_PER_YEAR;
                turning_magnet(&center, dipole, moon_a, moon_hours)
            }

            _ => solar_wind(au),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Magnetics {
    pub radius_m: f64,
    /// the part of the field around the body that swings back and forth
    pub outside: OutsideField,
    /// how strong the field of its own dynamo is now, at the equator, in T
    pub now_tesla: f64,
    /// how strong the field of its own dynamo was at the equator when its crust cooled, in T
    pub ancient_tesla: f64,
}

impl Magnetics {
    pub fn of(world: &World, body: &Body, orbit: &State, parent: Entity) -> Self {
        Self {
            radius_m: body.body_radius * METERS_PER_EARTH_RADIUS,
            outside: OutsideField::around(world, orbit, parent),
            now_tesla: body
                .magnetic_field
                .map_or(0.0, |dipole| dipole.surface_tesla),
            ancient_tesla: body.ancient_field.unwrap_or(0.0),
        }
    }
}

/// Get the changing magnetic field carried by the solar wind, `au` from the sun
fn solar_wind(au: f64) -> OutsideField {
    // the field along each of the two arms of the spiral that the Sun's spin winds it into, at 1 AU (Parker 1958)
    const ARM_NT: f64 = 3.5;
    // the field flips each time the next sector of the solar wind sweeps past, two each 27 day turn of the Sun
    const PERIOD_DAYS: f64 = 27.0;

    let field_swing = ARM_NT * (au.powi(-4) + au.powi(-2)).sqrt();

    OutsideField {
        nanotesla: field_swing,
        period_s: PERIOD_DAYS * SECONDS_PER_DAY,
    }
}

/// How far out from the center of a planet its field holds off the solar wind, earth radii (Chapman and Ferraro 1931)
fn magnetopause(radius: f64, dipole: Dipole, au: f64) -> f64 {
    // SRP at 1 AU in Pa
    const SRP_PA: f64 = 2e-9;

    let push = SRP_PA / au.powi(2);
    radius * (2.0 * dipole.surface_tesla.powi(2) / (MU_0 * push)).powf(1.0 / 6.0)
}

/// Get the changing magnetic field experienced by a moon inside a planet's magnetopause
fn turning_magnet(planet: &Body, dipole: Dipole, moon_a: f64, moon_hours: f64) -> OutsideField {
    let strength_at_moon = 1e9 * dipole.surface_tesla * (planet.body_radius / moon_a).powi(3); // (Khurana et al. 1998)
    let synodic_hours = 1.0 / (1.0 / planet.rotation_period_hours - 1.0 / moon_hours).abs();

    OutsideField {
        nanotesla: 2.0 * dipole.tilt.sin() * strength_at_moon,
        period_s: synodic_hours * SECONDS_PER_HOUR,
    }
}

/// How strongly a conductive ball inside a body responds to a changing magnetic field
/// Real part is the response in phase with the external field
/// Imaginary part is the response shifted by a quarter cycle
pub fn response(conductivity: f64, ball_m: f64, radius_m: f64, period_s: f64) -> Complex64 {
    // below this and the sum catastrophically cancels out too much and we lose precision
    const SMALL: f64 = 0.01;

    let omega = TAU / period_s;
    let skin_depth_m = (2.0 / (MU_0 * conductivity * omega)).sqrt(); // how deeply a field penetrates
    let z = Complex64::new(1.0, 1.0) * ball_m / skin_depth_m;
    let ball = if z.norm() < SMALL {
        // field penetrates most of the conductor, weaker induced currents
        -z * z / 15.0
    } else {
        // the skin is shallow compared to the full ball, stronger induced currents
        1.0 - 3.0 / (z * z) + 3.0 * cot(z) / z
    };
    ball * (ball_m / radius_m).powi(3)
}

fn cot(z: Complex64) -> Complex64 {
    let e = (2.0 * Complex64::i() * z).exp();
    Complex64::i() * (e + 1.0) / (e - 1.0)
}

/// How strongly the crust is, in nT
pub fn crust_nanotesla(crust: &GeomeRecipe, magnetics: &Magnetics) -> f64 {
    // the stripes over the southern highlands of Mars are about 200 km wide (Connerney et al. 1999)
    const PATCH_RADIUS_M: f64 = 1e5;
    // about as low as an orbit goes
    const HEIGHT_M: f64 = 1e5;

    let magnetic = crust.bulk().magnetic;
    let inside = magnetic.remanence * magnetics.ancient_tesla
        + magnetic.susceptibility * magnetics.now_tesla;
    // how much of the sky above the middle of the patch its top covers, less its bottom
    let slant = |depth: f64| depth / depth.hypot(PATCH_RADIUS_M);
    let seen = slant(HEIGHT_M + crust.thickness_m) - slant(HEIGHT_M);
    1e9 * inside.abs() / 2.0 * seen
}

/// A body as big as Europa, in a field that swings like the one Jupiter gives it
#[cfg(test)]
pub const EUROPA: Magnetics = Magnetics {
    radius_m: 1.561e6,
    outside: OutsideField {
        nanotesla: 200.0,
        period_s: 11.2 * SECONDS_PER_HOUR,
    },
    now_tesla: 0.0,
    ancient_tesla: 0.0,
};

/// A body like Earth, which keeps the field that its crust cooled in
#[cfg(test)]
pub const EARTH: Magnetics = Magnetics {
    radius_m: 6.371e6,
    outside: OutsideField {
        nanotesla: 5.0,
        period_s: 27.0 * SECONDS_PER_DAY,
    },
    now_tesla: 3.1e-5,
    ancient_tesla: 3.1e-5,
};

#[cfg(test)]
mod tests {
    use crate::sim::geomes::CrustGeome;

    use super::*;

    const EUROPA_M: f64 = 1.561e6;

    #[test]
    fn a_perfect_conductor_as_big_as_the_body_answers_in_full_and_an_insulator_not_at_all() {
        let hour = SECONDS_PER_HOUR;
        let metal = response(1e12, EUROPA_M, EUROPA_M, hour);
        assert!((metal.re - 1.0).abs() < 1e-3 && metal.im.abs() < 1e-3);
        assert!(response(1e-10, EUROPA_M, EUROPA_M, hour).norm() < 1e-6);
    }

    #[test]
    fn the_ocean_of_europa_answers_jupiter_at_over_four_fifths_and_lags_a_few_degrees() {
        // brine at 3 S/m under 20 km of ice, in a field that swings every 11.2 hours. Galileo found 0.97 (Kivelson et al. 2000)
        let europa = response(3.0, EUROPA_M - 2e4, EUROPA_M, 11.2 * SECONDS_PER_HOUR);
        assert!((0.85..1.0).contains(&europa.re));
        let lag = (-europa.im).atan2(europa.re).to_degrees();
        assert!((1.0..6.0).contains(&lag));
    }

    #[test]
    fn the_series_takes_over_smoothly_from_the_full_sum() {
        let at = |skin_depths: f64| {
            // the period that makes a ball of 1 m at 1 S/m this many skin depths in radius
            let omega = 2.0 * skin_depths.powi(2) / MU_0;
            response(1.0, 1.0, 1.0, TAU / omega)
        };
        let (below, above) = (
            at(0.01 / 2f64.sqrt() - 1e-12),
            at(0.01 / 2f64.sqrt() + 1e-12),
        );
        assert!((below - above).norm() < 1e-4 * below.norm());
    }

    fn jupiter() -> (Body, Dipole) {
        let dipole = Dipole {
            surface_tesla: 4.17e-4,
            tilt: 9.6f64.to_radians(),
        };
        let body = Body {
            category: Category::GasGiant,
            body_radius: 11.2,
            rotation_period_hours: 9.93,
            rotation_0: 0.0,
            atmos_pressure: 1e4,
            temperature: 165.0,
            core_mass_fraction: 0.05,
            volatiles: 0.0,
            crustal_metals: 0.0,
            tidal_heating: 0.0,
            magnetic_field: Some(dipole),
            ancient_field: None,
            density: 1.33,
            mu: 0.0,
        };
        (body, dipole)
    }

    #[test]
    fn jupiter_swings_the_field_at_europa_by_about_200_nt_every_11_hours() {
        let (jupiter, dipole) = jupiter();
        let europa = turning_magnet(&jupiter, dipole, 9.4 * 11.2, 85.2);
        assert!((150.0..250.0).contains(&europa.nanotesla));
        assert!((11.0..11.5).contains(&(europa.period_s / SECONDS_PER_HOUR)));
    }

    #[test]
    fn a_magnet_lined_up_with_the_spin_like_saturns_swings_nothing() {
        let (saturn, dipole) = jupiter();
        let aligned = Dipole {
            tilt: 0.0,
            ..dipole
        };
        assert_eq!(turning_magnet(&saturn, aligned, 50.0, 33.0).nanotesla, 0.0);
    }

    #[test]
    fn the_solar_wind_carries_5_nt_at_1_au() {
        assert!((4.0..6.0).contains(&solar_wind(1.0).nanotesla));
    }

    #[test]
    fn earths_field_holds_off_the_solar_wind_out_to_about_ten_earth_radii() {
        let earth = Dipole {
            surface_tesla: 3.1e-5,
            tilt: 0.0,
        };
        assert!((8.0..12.0).contains(&magnetopause(1.0, earth, 1.0)));
    }

    #[test]
    fn continents_and_sea_floors_stand_out_by_tens_of_nt_and_lunar_highlands_by_almost_none() {
        // Earth's crust gives tens of nT, 100 km up (Maus et al. 2009)
        let continent = crust_nanotesla(&CrustGeome::Felsic.recipe(), &EARTH);
        let sea_floor = crust_nanotesla(&CrustGeome::Basaltic.recipe(), &EARTH);
        assert!((30.0..300.0).contains(&continent));
        assert!((10.0..100.0).contains(&sea_floor));
        let moon = Magnetics {
            now_tesla: 0.0,
            ..EARTH
        };
        assert!(crust_nanotesla(&CrustGeome::Anorthositic.recipe(), &moon) < 1.0);
    }

    #[test]
    fn a_body_that_never_had_a_dynamo_has_no_magnetized_crust() {
        let felsic = CrustGeome::Felsic.recipe();
        assert_eq!(crust_nanotesla(&felsic, &EUROPA), 0.0);
    }
}
