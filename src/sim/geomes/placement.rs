use std::f64::consts::TAU;

use nalgebra_glm::{vec3, DVec3};
use rand::Rng;

use crate::sim::{
    atmosphere::{Atmosphere, Clouds},
    bodies::{Body, TileMap},
    geomes::{CrustGeome, GeomeStack, MantleGeome, SurfaceGeome, TrueGeomes},
};

const ICY: f64 = 0.05;
const IRON_RICH: f64 = 0.1;
const TIDALLY_HEATED: f64 = 0.6;

pub fn assign(body: &Body, tile_map: &TileMap, rng: &mut impl Rng) -> TrueGeomes {
    let heights = terrain_heights(tile_map, rng);
    let sea = sea_level(&heights, lowland_fraction(body));
    let craters = young_craters(rng);

    TrueGeomes(
        (0..tile_map.tris.len() as u32)
            .map(|i| {
                let dir = tile_map.tile_offset(i, 1.0);
                let temperature = body.surface_temperature(tile_map.latitude(i));
                let ejecta = craters // do any of the craters overlap with this tile?
                    .iter()
                    .any(|(center, cos_radius)| dir.dot(center) > *cos_radius);
                stack_at(body, temperature, heights[i as usize] < sea, ejecta)
            })
            .collect(),
    )
}

fn stack_at(body: &Body, temperature: f64, lowland: bool, ejecta: bool) -> GeomeStack {
    GeomeStack {
        surface: surface(body, temperature, ejecta),
        crust: crust(body, lowland),
        mantle: mantle(body),
    }
}

pub fn candidates(bodies: &[Body], tile_map: &TileMap) -> Vec<GeomeStack> {
    let mut latitudes: Vec<f64> = (0..tile_map.tris.len() as u32)
        .map(|i| tile_map.latitude(i))
        .collect();
    latitudes.sort_by(f64::total_cmp);
    latitudes.dedup();

    let mut possible = vec![false; GeomeStack::COUNT];
    // oh brother this guy STINKS
    for body in bodies {
        for &latitude in &latitudes {
            let temperature = body.surface_temperature(latitude);
            for lowland in [false, true] {
                for ejecta in [false, true] {
                    possible[stack_at(body, temperature, lowland, ejecta).index()] = true
                }
            }
        }
    }

    GeomeStack::all()
        .into_iter()
        .filter(|stack| possible[stack.index()])
        .collect()
}

/// Get random heights for each tile
fn terrain_heights(tile_map: &TileMap, rng: &mut impl Rng) -> Vec<f64> {
    const WAVES: usize = 8;
    const FREQUENCY: f64 = 3.0;
    let waves: Vec<(DVec3, f64)> = (0..WAVES)
        .map(|_| (random_direction(rng), rng.gen_range(0.0..TAU)))
        .collect();

    (0..tile_map.tris.len() as u32)
        .map(|i| {
            let dir = tile_map.tile_offset(i, 1.0);
            waves
                .iter()
                .map(|(normal, phase)| (FREQUENCY * normal.dot(&dir) + phase).sin())
                .sum()
        })
        .collect()
}

/// Get a random uniform point on the unit sphere
fn random_direction(rng: &mut impl Rng) -> DVec3 {
    let z: f64 = rng.gen_range(-1.0..1.0);
    let angle = rng.gen_range(0.0..TAU);
    let ring = (1.0 - z * z).sqrt();
    // I think this sweeps out equal areas on S^3
    vec3(ring * angle.cos(), ring * angle.sin(), z)
}

/// How much of a rocky body is lava plains
/// Big bodies and/or tidally heated bodies are more active down there
fn lowland_fraction(body: &Body) -> f64 {
    (0.6 * body.body_radius + body.tidal_heating).min(1.0)
}

/// The height with `fraction` of the tiles below it
fn sea_level(heights: &[f64], fraction: f64) -> f64 {
    let mut sorted = heights.to_vec();
    sorted.sort_by(f64::total_cmp);
    let count = (sorted.len() as f64 * fraction).round() as usize;
    sorted.get(count).copied().unwrap_or(f64::INFINITY)
}

/// Generate a vec of a couple young craters, (dir, cos(radius))
fn young_craters(rng: &mut impl Rng) -> Vec<(DVec3, f64)> {
    (0..rng.gen_range(0..=2))
        .map(|_| (random_direction(rng), rng.gen_range(0.1f64..0.3).cos()))
        .collect()
}

fn surface(body: &Body, temperature: f64, ejecta: bool) -> Option<SurfaceGeome> {
    // thinner than this and ice sublimes in a vacuum
    const AIRLESS_BAR: f64 = 1e-3;
    // thicker than this and small impactors burn up and weather erases regolith
    const SHIELDING_BAR: f64 = 0.1;
    const FROST_POINT_K: f64 = 200.0;
    const VACUUM_ICE_K: f64 = 83.0;
    const ICE_SHEET_K: f64 = 263.0;

    let young_surface = body.atmos_pressure > SHIELDING_BAR || body.tidal_heating > TIDALLY_HEATED;
    let humid = Atmosphere::of(body).is_some_and(|air| air.clouds == Clouds::Water);
    let ice_survives_below = if body.atmos_pressure < AIRLESS_BAR {
        VACUUM_ICE_K
    } else if humid {
        ICE_SHEET_K
    } else {
        FROST_POINT_K
    };

    if ejecta && !young_surface {
        // ancient ejecta just sitting there for millions of years
        Some(SurfaceGeome::ImpactEjecta)
    } else if body.volatiles > 0.0 && temperature < ice_survives_below {
        // water ice on the surface
        Some(SurfaceGeome::WaterIce)
    } else if young_surface {
        // lava flows
        None
    } else {
        // dirt
        Some(SurfaceGeome::Regolith)
    }
}

fn crust(body: &Body, lowland: bool) -> CrustGeome {
    const FLOTATION_RADIUS: f64 = 0.4;

    if body.volatiles > ICY {
        CrustGeome::Ice
    }
    // lava pools are dense and pull down into basins
    else if lowland {
        if body.crustal_metals > IRON_RICH {
            CrustGeome::Mafic
        } else {
            CrustGeome::Basaltic
        }
    } else if body.habitable() {
        // liquid water = granite!!
        CrustGeome::Felsic
    } else if body.body_radius < FLOTATION_RADIUS && body.crustal_metals > IRON_RICH {
        // plagioclase floats on a small body's dense iron magma
        CrustGeome::Anorthositic
    } else {
        // booooooring
        CrustGeome::Basaltic
    }
}

fn mantle(body: &Body) -> MantleGeome {
    const OCEAN_RADIUS: f64 = 0.4;
    // a core this heavy reaches up to the crust (Hauck et al. 2013)
    const CORE_UNDER_CRUST: f64 = 0.55;

    // water needs heat, from tidal heating or geothermals
    let heated = body.tidal_heating > TIDALLY_HEATED || body.body_radius > OCEAN_RADIUS;
    if body.volatiles > ICY && heated {
        MantleGeome::Ocean
    } else if body.core_mass_fraction > CORE_UNDER_CRUST {
        MantleGeome::Iron
    } else {
        MantleGeome::Rock
    }
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;

    use super::*;
    use crate::sim::bodies::Category;

    /// Airless, dry, and far enough out to have kept iron in its rock
    fn moon() -> Body {
        Body {
            category: Category::Dwarf,
            body_radius: 0.27,
            rotation_period_hours: 708.0,
            rotation_0: 0.0,
            atmos_pressure: 1e-12,
            temperature: 270.0,
            core_mass_fraction: 0.05,
            volatiles: 0.0,
            crustal_metals: 0.3,
            tidal_heating: 0.0,
            magnetic_field: None,
            ancient_field: None,
            density: 3.3,
            mu: 0.0,
        }
    }

    #[test]
    fn the_moon_has_mafic_maria_and_anorthositic_highlands_under_regolith() {
        let moon = moon();
        assert_eq!(crust(&moon, true), CrustGeome::Mafic);
        assert_eq!(crust(&moon, false), CrustGeome::Anorthositic);
        assert_eq!(surface(&moon, 287.0, false), Some(SurfaceGeome::Regolith));
    }

    #[test]
    fn earth_has_basalt_sea_floors_granite_continents_and_bare_rock() {
        let earth = Body {
            body_radius: 1.0,
            atmos_pressure: 1.0,
            temperature: 288.0,
            crustal_metals: 0.03,
            ..moon()
        };
        assert_eq!(crust(&earth, true), CrustGeome::Basaltic);
        assert_eq!(crust(&earth, false), CrustGeome::Felsic);
        assert_eq!(surface(&earth, 288.0, true), None);
    }

    #[test]
    fn io_is_all_fresh_lava() {
        let io = Body {
            body_radius: 0.29,
            volatiles: 0.03,
            tidal_heating: 0.92,
            ..moon()
        };
        assert_eq!(lowland_fraction(&io), 1.0);
        assert_eq!(crust(&io, true), CrustGeome::Mafic);
        assert_eq!(surface(&io, 130.0, true), None);
    }

    #[test]
    fn europa_is_bare_ice_over_an_ocean() {
        let europa = Body {
            body_radius: 0.245,
            temperature: 114.0,
            volatiles: 0.075,
            tidal_heating: 0.8,
            ..moon()
        };
        assert_eq!(mantle(&europa), MantleGeome::Ocean);
        assert_eq!(crust(&europa, true), CrustGeome::Ice);
        assert_eq!(
            surface(&europa, europa.surface_temperature(0.0), true),
            None
        );
    }

    #[test]
    fn ganymede_has_dark_dust_at_the_equator_and_frost_near_the_poles() {
        let ganymede = Body {
            body_radius: 0.41,
            temperature: 114.0,
            volatiles: 0.18,
            tidal_heating: 0.5,
            ..moon()
        };
        let equator = ganymede.surface_temperature(0.0);
        let polar = ganymede.surface_temperature(80f64.to_radians());
        assert_eq!(mantle(&ganymede), MantleGeome::Ocean);
        assert_eq!(
            surface(&ganymede, equator, false),
            Some(SurfaceGeome::Regolith)
        );
        assert_eq!(
            surface(&ganymede, polar, false),
            Some(SurfaceGeome::WaterIce)
        );
    }

    #[test]
    fn sea_level_puts_the_right_share_of_tiles_below_it() {
        let heights = [3.0, 1.0, 4.0, 2.0];
        assert_eq!(sea_level(&heights, 0.0), 1.0);
        assert_eq!(sea_level(&heights, 0.5), 3.0);
        assert_eq!(sea_level(&heights, 1.0), f64::INFINITY);
    }

    #[test]
    fn every_tile_gets_a_stack_and_the_plains_cover_their_share() {
        let tile_map = TileMap::new(crate::render::icosphere::generate(2).tile_tris);
        let mut rng = rand::rngs::StdRng::seed_from_u64(0);
        let geomes = assign(&moon(), &tile_map, &mut rng);
        let maria = geomes
            .0
            .iter()
            .filter(|g| g.crust == CrustGeome::Mafic)
            .count();
        assert_eq!(geomes.0.len(), tile_map.tris.len());
        assert_eq!(
            maria,
            (tile_map.tris.len() as f64 * lowland_fraction(&moon())).round() as usize
        );
    }

    #[test]
    fn humid_air_keeps_ice_caps_on_cold_ground_but_not_on_warm() {
        let earth = Body {
            atmos_pressure: 1.0,
            temperature: 289.0,
            volatiles: 2e-4,
            ..moon()
        };
        assert_eq!(surface(&earth, 250.0, false), Some(SurfaceGeome::WaterIce));
        assert_eq!(surface(&earth, 280.0, false), None);
    }

    #[test]
    fn dry_thin_air_keeps_frost_only_on_far_colder_ground() {
        let mars = Body {
            atmos_pressure: 0.006,
            temperature: 210.0,
            volatiles: 2e-4,
            ..moon()
        };
        assert_eq!(surface(&mars, 230.0, false), Some(SurfaceGeome::Regolith));
        assert_eq!(surface(&mars, 180.0, false), Some(SurfaceGeome::WaterIce));
    }

    #[test]
    fn mercury_has_its_core_under_the_crust_but_the_moon_has_rock_rich_in_iron() {
        let mercury = Body {
            body_radius: 0.38,
            core_mass_fraction: 0.7,
            crustal_metals: 0.01,
            ..moon()
        };
        assert_eq!(mantle(&mercury), MantleGeome::Iron);
        assert_eq!(mantle(&moon()), MantleGeome::Rock);
    }
}
