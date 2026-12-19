use std::{f64::consts::TAU, sync::LazyLock};

use nalgebra_glm::{vec3, DVec3};
use rand::Rng;

use crate::sim::{
    atmosphere::{Atmosphere, Clouds},
    bodies::{Body, TileMap},
    minerals::{GeomeRecipe, Mineral, Spectrum},
};

// TODO:
// - Sulfur volatiles
// - methane volatiles (and seas?!)
// - tholin regolith
// - carbon dioxide ice
// - liquid water seas? lava seas?
/// Loose, often not-dense stuff on the surface of the body
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceGeome {
    WaterIce,
    Regolith, // silicate dust
    ImpactEjecta,
}

// TODO:
// - ultramafic (for Nickel and platinum group metals)
// - pegmatitic (lithium! REEs, beryllium, tantalum/niobium)
// - carbonatic (REEs, phosphorus/apatite, niobium, exotic carbonates)
// - clay
// - metallic
/// What makes up the outer crust of the body, gives the bulk structural materials
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrustGeome {
    Ice,
    Mafic,
    Anorthositic,
    Basaltic,
    Felsic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MantleGeome {
    Rock,
    Ocean,
    Iron,
}

impl SurfaceGeome {
    /// Lists every surface geome
    pub const ALL: [SurfaceGeome; 3] = [
        SurfaceGeome::WaterIce,
        SurfaceGeome::Regolith,
        SurfaceGeome::ImpactEjecta,
    ];
}

impl CrustGeome {
    /// Lists every crust geome
    pub const ALL: [CrustGeome; 5] = [
        CrustGeome::Ice,
        CrustGeome::Mafic,
        CrustGeome::Anorthositic,
        CrustGeome::Basaltic,
        CrustGeome::Felsic,
    ];
}

impl MantleGeome {
    /// Lists every mantle geome
    pub const ALL: [MantleGeome; 3] = [MantleGeome::Rock, MantleGeome::Ocean, MantleGeome::Iron];
}

impl SurfaceGeome {
    pub fn recipe(self, crust: CrustGeome) -> GeomeRecipe {
        match self {
            SurfaceGeome::WaterIce => GeomeRecipe {
                minerals: &[(Mineral::WaterIce, 1.0)],
                porosity: 0.5,
                grain_size_um: 100.0,
                weathering: 0.0,
                thickness_m: 0.1,
                clast_size_m: Some(100e-6),
            },
            // Lunar regolith from Carrier et al. (1991)
            SurfaceGeome::Regolith => GeomeRecipe {
                minerals: crust.recipe().minerals,
                porosity: 0.5,
                grain_size_um: 70.0,
                weathering: 1.0,
                thickness_m: 5.0,
                clast_size_m: Some(70e-6),
            },
            SurfaceGeome::ImpactEjecta => GeomeRecipe {
                minerals: crust.recipe().minerals,
                porosity: 0.4,
                grain_size_um: crust.recipe().grain_size_um,
                weathering: 0.0,
                thickness_m: 10.0,
                clast_size_m: Some(0.1), // (Bandfield et al. 2011)
            },
        }
    }
}

impl CrustGeome {
    pub fn recipe(self) -> GeomeRecipe {
        // generate solid rock with a few percent of cracks, and crystals half a mm across
        let rock = |minerals, thickness_m| GeomeRecipe {
            minerals,
            porosity: 0.05,
            grain_size_um: 500.0,
            weathering: 0.0,
            thickness_m,
            clast_size_m: None,
        };

        match self {
            // The ice shell of Europa, about 20 km thick, with a little hydrated clay in it
            CrustGeome::Ice => GeomeRecipe {
                minerals: &[(Mineral::WaterIce, 0.95), (Mineral::Smectite, 0.05)],
                porosity: 0.05,
                grain_size_um: 1000.0,
                weathering: 0.0,
                thickness_m: 2e4,
                clast_size_m: None,
            },
            // High-titanium mare basalt, as brought back by Apollo 11 and 17, in flows about 1 km deep
            CrustGeome::Mafic => rock(
                &[
                    (Mineral::Augite, 0.48),
                    (Mineral::Plagioclase, 0.27),
                    (Mineral::Ilmenite, 0.20),
                    (Mineral::Olivine, 0.05),
                ],
                1e3,
            ),
            // The feldspar-rich crust of the lunar highlands, about 40 km deep
            CrustGeome::Anorthositic => rock(
                &[
                    (Mineral::Plagioclase, 0.75),
                    (Mineral::Orthopyroxene, 0.22),
                    (Mineral::Olivine, 0.03),
                ],
                4e4,
            ),
            // Basalt with ordinary iron, like the sea floors of Earth, about 7 km deep
            CrustGeome::Basaltic => rock(
                &[
                    (Mineral::Plagioclase, 0.47),
                    (Mineral::Augite, 0.38),
                    (Mineral::Olivine, 0.10),
                    (Mineral::Ilmenite, 0.03),
                    (Mineral::Magnetite, 0.02), // (Vine and Matthews 1963)
                ],
                7e3,
            ),
            // Granite, like the continents of Earth, about 35 km deep
            CrustGeome::Felsic => rock(
                &[
                    (Mineral::Orthoclase, 0.35),
                    (Mineral::Quartz, 0.30),
                    (Mineral::Plagioclase, 0.28),
                    (Mineral::Orthopyroxene, 0.05),
                    (Mineral::Magnetite, 0.02),
                ],
                3.5e4,
            ),
        }
    }
}

impl MantleGeome {
    pub fn recipe(self) -> GeomeRecipe {
        let deep = |minerals, grain_size_um| GeomeRecipe {
            minerals,
            porosity: 0.0,
            grain_size_um,
            weathering: 0.0,
            thickness_m: f64::INFINITY,
            clast_size_m: None,
        };
        match self {
            // Pyrolite, with crystals a few mm across
            MantleGeome::Rock => deep(
                &[
                    (Mineral::Olivine, 0.60),
                    (Mineral::Orthopyroxene, 0.25),
                    (Mineral::Augite, 0.15),
                ],
                5000.0,
            ),
            // a liquid has no grains
            MantleGeome::Ocean => deep(&[(Mineral::Brine, 1.0)], 0.0),
            MantleGeome::Iron => deep(&[(Mineral::IronNickel, 1.0)], 5000.0),
        }
    }
}

// TODO: More cool local features like:
// - Volcanoes, plumes, vents
/// Full slice down
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeomeStack {
    pub surface: Option<SurfaceGeome>,
    pub crust: CrustGeome,
    pub mantle: MantleGeome,
}

impl GeomeStack {
    /// Gives every geome stack that a tile can have
    pub fn all() -> Vec<GeomeStack> {
        let mut stacks = vec![];
        for surface in std::iter::once(None).chain(SurfaceGeome::ALL.map(Some)) {
            for crust in CrustGeome::ALL {
                for mantle in MantleGeome::ALL {
                    stacks.push(GeomeStack {
                        surface,
                        crust,
                        mantle,
                    });
                }
            }
        }
        stacks
    }

    pub fn layers(&self) -> Vec<GeomeRecipe> {
        let mut layers: Vec<GeomeRecipe> = self
            .surface
            .map(|surface| surface.recipe(self.crust))
            .into_iter()
            .collect();
        layers.push(self.crust.recipe());
        layers.push(self.mantle.recipe());
        layers
    }

    /// Get how much each layer contributes to a measurement made at a given depth sensitivity
    pub fn depth_weights(&self, depth_m: f64) -> Vec<(GeomeRecipe, f64)> {
        let mut top = 0.0;
        self.layers()
            .into_iter()
            .map(|layer| {
                let bottom = top + layer.thickness_m;
                // measurements get exponentially less sensitive as depth increases
                let weight = (-top / depth_m).exp() - (-bottom / depth_m).exp();
                top = bottom;
                (layer, weight)
            })
            .collect()
    }

    pub fn top(&self) -> GeomeRecipe {
        match self.surface {
            Some(surface) => surface.recipe(self.crust),
            None => self.crust.recipe(),
        }
    }

    pub fn spectrum(&self) -> Spectrum {
        SPECTRA
            .iter()
            .find(|(stack, _)| stack == self)
            .expect("SPECTRA holds every stack")
            .1
    }

    pub fn single_scattering_albedo(&self) -> f64 {
        self.spectrum().albedo[1]
    }
}

static SPECTRA: LazyLock<Vec<(GeomeStack, Spectrum)>> = LazyLock::new(|| {
    GeomeStack::all()
        .into_iter()
        .map(|stack| (stack, stack.top().spectrum()))
        .collect()
});

pub struct TrueGeomes(pub Vec<GeomeStack>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Surface,
    Crust,
    Mantle,
}

impl Layer {
    /// Lists every layer, from the top down
    pub const ALL: [Layer; 3] = [Layer::Surface, Layer::Crust, Layer::Mantle];

    /// Gives the geome of this layer in `stack`
    pub fn geome(self, stack: &GeomeStack) -> Geome {
        match self {
            Layer::Surface => Geome::Surface(stack.surface),
            Layer::Crust => Geome::Crust(stack.crust),
            Layer::Mantle => Geome::Mantle(stack.mantle),
        }
    }

    /// List every geome of this layer
    pub fn geomes(self) -> Vec<Geome> {
        match self {
            Layer::Surface => std::iter::once(None)
                .chain(SurfaceGeome::ALL.map(Some))
                .map(Geome::Surface)
                .collect(),
            Layer::Crust => CrustGeome::ALL.map(Geome::Crust).to_vec(),
            Layer::Mantle => MantleGeome::ALL.map(Geome::Mantle).to_vec(),
        }
    }
}

/// Names one geome in one layer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geome {
    Surface(Option<SurfaceGeome>),
    Crust(CrustGeome),
    Mantle(MantleGeome),
}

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
                GeomeStack {
                    surface: surface(body, temperature, ejecta),
                    crust: crust(body, heights[i as usize] < sea),
                    mantle: mantle(body),
                }
            })
            .collect(),
    )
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
    use crate::sim::{bodies::Category, minerals::Element};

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

    fn over(surface: Option<SurfaceGeome>, crust: CrustGeome) -> GeomeStack {
        GeomeStack {
            surface,
            crust,
            mantle: MantleGeome::Rock,
        }
    }

    #[test]
    fn dust_darkens_the_crust_but_maria_stay_darker_than_highlands() {
        let dust = Some(SurfaceGeome::Regolith);
        assert!(
            over(dust, CrustGeome::Mafic).single_scattering_albedo()
                < over(None, CrustGeome::Mafic).single_scattering_albedo()
        );
        assert!(
            over(dust, CrustGeome::Mafic).single_scattering_albedo()
                < over(dust, CrustGeome::Anorthositic).single_scattering_albedo()
        );
    }

    #[test]
    fn frost_is_brighter_than_any_bare_crust() {
        for crust in CrustGeome::ALL {
            assert!(
                over(Some(SurfaceGeome::WaterIce), crust).single_scattering_albedo()
                    > over(None, crust).single_scattering_albedo()
            );
        }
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

    /// oxidize an element
    fn oxide(recipe: GeomeRecipe, element: Element, oxygens: f64) -> f64 {
        let m = element.atomic_mass();
        let factor = (m + oxygens * Element::O.atomic_mass()) / m;
        100.0 * recipe.bulk().elements.share(element) * factor
    }

    #[test]
    fn mafic_crust_is_as_rich_in_iron_and_titanium_as_the_apollo_11_and_17_basalts() {
        // FeO 18 to 20 and TiO2 9 to 13 wt%, from the Lunar Sourcebook (Heiken et al. 1991)
        let mafic = CrustGeome::Mafic.recipe();
        assert!((18.0..21.0).contains(&oxide(mafic, Element::Fe, 1.0)));
        assert!((9.0..13.0).contains(&oxide(mafic, Element::Ti, 2.0)));
    }

    #[test]
    fn basaltic_crust_is_like_the_sea_floors_of_earth() {
        // FeO 10.4 and TiO2 1.7 wt% in the mean mid-ocean ridge basalt of Gale et al. (2013)
        let basaltic = CrustGeome::Basaltic.recipe();
        assert!((8.5..11.5).contains(&oxide(basaltic, Element::Fe, 1.0)));
        assert!((1.0..2.5).contains(&oxide(basaltic, Element::Ti, 2.0)));
    }

    #[test]
    fn anorthositic_crust_is_like_the_lunar_highlands() {
        // Al2O3 about 28 and FeO 3 to 6 wt% in the feldspathic lunar meteorites (Korotev et al. 2003)
        let highlands = CrustGeome::Anorthositic.recipe();
        assert!((26.0..30.0).contains(&oxide(highlands, Element::Al, 1.5)));
        assert!((3.0..6.0).contains(&oxide(highlands, Element::Fe, 1.0)));
    }

    #[test]
    fn felsic_crust_has_as_much_silica_as_the_continents_of_earth() {
        // SiO2 66.6 wt% in the upper continental crust (Rudnick and Gao 2014)
        let felsic = CrustGeome::Felsic.recipe();
        assert!((64.0..70.0).contains(&oxide(felsic, Element::Si, 2.0)));
    }

    #[test]
    fn rock_mantle_is_as_rich_in_magnesium_as_pyrolite() {
        // MgO 37.8 wt% in the pyrolite of McDonough and Sun (1995)
        let mantle = MantleGeome::Rock.recipe();
        assert!((36.0..40.0).contains(&oxide(mantle, Element::Mg, 1.0)));
        assert!((3.3..3.4).contains(&mantle.bulk().density));
    }

    #[test]
    fn regolith_on_the_moon_is_about_one_and_a_half_times_as_dense_as_water() {
        // 1.45 to 1.7 g/cm^3 in the top 60 cm, from Carrier et al. (1991)
        for crust in [CrustGeome::Mafic, CrustGeome::Anorthositic] {
            let density = SurfaceGeome::Regolith.recipe(crust).bulk().density;
            assert!((1.4..1.75).contains(&density), "{crust:?}: {density}");
        }
    }

    #[test]
    fn regolith_and_ejecta_are_made_of_the_crust_below_them() {
        let crust = CrustGeome::Mafic.recipe().bulk().elements;
        for surface in [SurfaceGeome::Regolith, SurfaceGeome::ImpactEjecta] {
            assert_eq!(surface.recipe(CrustGeome::Mafic).bulk().elements, crust);
        }
    }

    #[test]
    fn radar_sees_an_ice_crust_as_ice() {
        let ice = CrustGeome::Ice.recipe().bulk().dielectric.unwrap();
        assert!((2.9..3.3).contains(&ice.permittivity));
    }

    #[test]
    fn an_ocean_conducts_a_million_times_better_than_rock_and_iron_reflects_radar() {
        let ocean = MantleGeome::Ocean.recipe().bulk().magnetic.conductivity;
        let rock = MantleGeome::Rock.recipe().bulk().magnetic.conductivity;
        assert!(ocean > 1e6 * rock);
        assert_eq!(MantleGeome::Iron.recipe().bulk().dielectric, None);
    }

    #[test]
    fn every_top_layer_scatters_light_back() {
        for stack in GeomeStack::all() {
            let spectrum = stack.spectrum();
            assert!(
                spectrum.albedo.iter().all(|w| (0.0..1.0).contains(w)),
                "{stack:?}"
            );
        }
    }

    #[test]
    fn a_shallow_signal_comes_from_the_top_layer_and_a_deep_one_from_every_layer() {
        let stack = GeomeStack {
            surface: Some(SurfaceGeome::Regolith),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let shares = |depth_m| -> Vec<f64> {
            stack
                .depth_weights(depth_m)
                .iter()
                .map(|(_, w)| *w)
                .collect()
        };
        assert_eq!(shares(1e-5), [1.0, 0.0, 0.0]);
        let deep = shares(100.0);
        assert!(deep.iter().all(|&w| w > 0.0));
        assert!((deep.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        // 5 m of regolith over 100 m depth sends 1 - exp(-0.05) of the signal
        assert!((deep[0] - (1.0 - (-0.05f64).exp())).abs() < 1e-12);
    }

    #[test]
    fn felsic_crust_has_as_much_thorium_as_the_continents_and_the_basalts_far_less() {
        // Th 10.5 ppm in the upper continental crust (Rudnick and Gao 2014), and 0.1 to 1 ppm in mare and sea floor basalts
        let thorium = |crust: CrustGeome| 1e6 * crust.recipe().bulk().elements.share(Element::Th);
        assert!((7.0..14.0).contains(&thorium(CrustGeome::Felsic)));
        for crust in [CrustGeome::Mafic, CrustGeome::Basaltic] {
            assert!((0.1..1.0).contains(&thorium(crust)), "{crust:?}");
        }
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
