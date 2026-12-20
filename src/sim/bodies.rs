use std::{
    f64::consts::{PI, TAU},
    ops::Range,
};

use apricot::geometry::{ray::Ray, tri::Tri};
use hecs::Entity;
use nalgebra_glm::{rotate_z_vec3, DVec3, Vec3};

use crate::astro::{
    epoch::EphemerisTime,
    units::{G, HOURS_PER_YEAR, LITTLE_G, SECONDS_PER_HOUR},
};

pub const HABITABLE_BAR: Range<f64> = 0.8..1.5;
pub const HABITABLE_K: Range<f64> = 270.0..300.0;

/// Celestial bodies
#[derive(Debug, Clone, Copy)]
pub struct Body {
    pub category: Category,
    pub body_radius: f64, // In earth radii
    pub rotation_period_hours: f64,
    pub rotation_0: f64,         // [rad]
    pub atmos_pressure: f64,     // In bar
    pub temperature: f64,        // In K
    pub core_mass_fraction: f64, // how much the core takes up the mass of the body
    pub volatiles: f64,          // ice mass frac
    pub crustal_metals: f64,     // how much iron is bound up by oxygen
    pub tidal_heating: f64,      // motion of the ocean, or whatever
    pub magnetic_field: Option<Dipole>,
    pub ancient_field: Option<f64>,
    pub density: f64, // In g/cm^3
    pub mu: f64,      // In (earth radii)^3 * years^-2
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dipole {
    /// how strong the field is at the equator of the surface/cloud tops, in T
    pub surface_tesla: f64,
    /// angle between the magnet and the spin axis [rad]
    pub tilt: f64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Category {
    Dwarf,
    SubEarth,
    EarthLike,
    SuperEarth,
    MiniNeptune,
    GasGiant,
    Star,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileClass(pub u32);

impl TileClass {
    pub const FINEST: u32 = 3;
}

impl Body {
    pub fn gaseous(&self) -> bool {
        matches!(
            self.category,
            Category::MiniNeptune | Category::GasGiant | Category::Star
        )
    }

    pub fn mass(&self) -> f64 {
        self.mu / G
    }

    pub fn habitable(&self) -> bool {
        HABITABLE_BAR.contains(&self.atmos_pressure) && HABITABLE_K.contains(&self.temperature)
    }

    pub fn is_giant(&self) -> bool {
        self.body_radius > 2.5
    }

    pub fn tile_class(&self) -> Option<TileClass> {
        const MARS_RADIUS: f64 = 0.532;
        // the largest body radius that gets the 20-sided icosphere
        const COARSEST_RADIUS: f64 = MARS_RADIUS / 4.0;

        if self.gaseous() {
            return None;
        }
        // twice the radius has four times the area, so each split keeps tiles about the same area
        let splits = (self.body_radius / COARSEST_RADIUS).log2().ceil().max(0.0) as u32;
        Some(TileClass(splits.min(TileClass::FINEST)))
    }

    /// The temperature that sunlight alone gives the body
    pub fn equilibrium_temperature(&self) -> f64 {
        self.temperature / greenhouse_factor(self.atmos_pressure)
    }

    pub fn surface_temperature(&self, latitude: f64) -> f64 {
        // transport scales with pressure * day length^2 (Williams & Kasting 1997), calibrated on Earth
        const STEFAN_BOLTZMANN: f64 = 5.670e-8; // W m^-2 K^-4
        /// How well Earth's atmosphere carries heat poleward, in W m^-2 K^-1
        const EARTH_HEAT_TRANSPORT: f64 = 0.6;
        /// The floor of the Moon's permanently shadowed craters, kept warm by the interior
        const COLDEST_SURFACE_K: f64 = 25.0;

        // average sunlight, relative to body's average
        let sunlight = 4.0 / PI * latitude.cos();

        // W m^-2 per K, how much more a warmer patch radiates, and how much the air carries away
        let cooling = 4.0 * STEFAN_BOLTZMANN * self.temperature.powi(3);
        let transport = EARTH_HEAT_TRANSPORT
            * self.atmos_pressure
            * (self.rotation_period_hours / 24.0).powi(2);
        let kept = cooling / (cooling + 6.0 * transport);

        let emitted = 1.0 + kept * (sunlight - 1.0);
        (self.temperature * emitted.powf(0.25)).max(COLDEST_SURFACE_K)
    }

    /// the pull of gravity at the surface, or at the cloud tops
    pub fn surface_gravity(&self) -> f64 {
        LITTLE_G * self.mass() / self.body_radius.powi(2)
    }

    pub fn spin_at(&self, t: EphemerisTime) -> Spin {
        assert!(self.rotation_period_hours > 0.0, "every body spins"); // flip the axis for retrograde orbit
        let hours = (t - EphemerisTime::epoch()).as_secs() / SECONDS_PER_HOUR;
        let turns = hours / self.rotation_period_hours;
        Spin {
            angle: (self.rotation_0 + TAU * turns.fract()).rem_euclid(TAU),
        }
    }

    /// how fast the body turns, in radians per year
    pub fn spin_rate(&self) -> f64 {
        TAU * HOURS_PER_YEAR / self.rotation_period_hours
    }

    pub fn core_share(&self) -> f64 {
        self.core_mass_fraction * (1.0 - self.volatiles)
    }
}

pub fn greenhouse_factor(atmos_pressure: f64) -> f64 {
    let inv_greenhouse = (1.51 / (atmos_pressure + 1.51)).max(0.03);
    inv_greenhouse.powf(-0.25)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spin {
    /// The angle that the body has turned, in radians, below one full turn
    pub angle: f64,
}

impl Spin {
    pub fn to_space(&self, v: DVec3) -> DVec3 {
        rotate_z_vec3(&v, self.angle)
    }

    pub fn to_body(&self, v: DVec3) -> DVec3 {
        rotate_z_vec3(&v, -self.angle)
    }
}

/// Tags a building entity with the tile index it occupies on its parent body
pub struct SurfaceTile {
    pub index: u32,
}

/// Per-body component tracking tile occupancy and the face-centroid directions
pub struct TileMap {
    pub occupants: Vec<Option<Entity>>,
    pub tris: Vec<Tri>,
    /// the faces that each split of the icosahedron made on the way to the tiles, coarsest first
    parents: Vec<Vec<Tri>>,
}

impl TileMap {
    pub fn new(tris: Vec<Tri>) -> Self {
        let n = tris.len();
        Self {
            occupants: vec![None; n],
            parents: parents_of(&tris),
            tris,
        }
    }

    pub fn is_free(&self, index: u32) -> bool {
        self.occupant(index).is_none()
    }

    pub fn occupy(&mut self, index: u32, entity: Entity) {
        self.occupants[index as usize] = Some(entity);
    }

    pub fn free(&mut self, index: u32) {
        self.occupants[index as usize] = None;
    }

    pub fn occupant(&self, index: u32) -> Option<Entity> {
        self.occupants[index as usize]
    }

    /// Surface position offset for a tile, scaled to the body radius
    pub fn tile_offset(&self, index: u32, radius: f64) -> DVec3 {
        let t = self.tris[index as usize];
        let dir: DVec3 = ((t.v0() + t.v1() + t.v2()) / 3.0_f32).normalize().cast();
        dir * radius
    }

    /// Get the latitude of `index`th tile, in radians
    pub fn latitude(&self, index: u32) -> f64 {
        let dir = self.tile_offset(index, 1.0);
        dir.z.atan2(dir.x.hypot(dir.y))
    }

    /// Find the tile index in the direction `dir` from the center of the body, if the body has any tiles
    pub fn tile_at(&self, dir: DVec3) -> Option<u32> {
        let dir: Vec3 = dir.cast();
        if self.tris.is_empty() {
            return None;
        }

        // get the (scaled) dot product of the tri normal and dir
        let closeness = |tri: &Tri| tri.normal().dot(&dir) / tri.normal().dot(&tri.v0());
        // the face at dir will have the largest dot product of its siblings
        let nearest = |tris: &[Tri], first: usize, count: usize| {
            (first..first + count)
                .max_by(|&a, &b| closeness(&tris[a]).total_cmp(&closeness(&tris[b])))
                .expect("every face has siblings")
        };

        let mut levels = self.parents.iter().chain([&self.tris]);
        let top = levels
            .next()
            .expect("a body with tiles has at least its tiles");
        let mut face = nearest(top, 0, top.len());
        for tris in levels {
            face = nearest(tris, 4 * face, 4);
        }
        Some(face as u32)
    }

    /// True if the direction `dir` from the center of the body goes through the tile `index`
    pub fn contains(&self, index: u32, dir: DVec3) -> bool {
        let ray = Ray::new(Vec3::zeros(), dir.cast());
        self.tris[index as usize]
            .raycast(&ray, 0.0..f32::INFINITY)
            .is_some()
    }
}

fn parents_of(tiles: &[Tri]) -> Vec<Vec<Tri>> {
    const ICOSAHEDRON_FACES: usize = 20;
    let mut levels = vec![];
    let mut faces = tiles.to_vec();
    while faces.len() > ICOSAHEDRON_FACES {
        faces = faces
            .chunks_exact(4)
            .map(|split| Tri::new(split[0].v0(), split[1].v1(), split[2].v2()))
            .collect();
        levels.push(faces.clone());
    }
    levels.reverse();
    levels
}

pub struct TileSets(pub Vec<Vec<Tri>>);

impl TileSets {
    pub fn for_class(&self, class: TileClass) -> &Vec<Tri> {
        &self.0[class.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use nalgebra_glm::vec3;

    use crate::astro::units::METERS_PER_SECOND_PER_EARTH_RADII_PER_YEAR;

    use super::*;

    fn body(atmos_pressure: f64, rotation_period_hours: f64, temperature: f64) -> Body {
        Body {
            category: Category::EarthLike,
            body_radius: 1.0,
            rotation_period_hours,
            rotation_0: 0.0,
            atmos_pressure,
            temperature,
            core_mass_fraction: 0.3,
            volatiles: 0.0,
            crustal_metals: 0.2,
            tidal_heating: 0.0,
            magnetic_field: None,
            ancient_field: None,
            density: 5.5,
            mu: 0.0,
        }
    }

    #[test]
    fn an_airless_body_has_cold_poles() {
        let moon = body(1e-12, 708.0, 270.0);
        assert!(
            moon.surface_temperature(0.0) - moon.surface_temperature(80f64.to_radians()) > 80.0
        );
    }

    #[test]
    fn a_thick_slow_atmosphere_evens_it_out() {
        let venus = body(92.0, 5832.0, 737.0);
        assert!(
            (venus.surface_temperature(0.0) - venus.surface_temperature(80f64.to_radians())).abs()
                < 1.0
        );
    }

    #[test]
    fn earth_comes_out_close_to_the_real_thing() {
        let earth = body(1.0, 24.0, 288.0);
        assert!((290.0..310.0).contains(&earth.surface_temperature(0.0)));
        assert!((215.0..255.0).contains(&earth.surface_temperature(PI / 2.0)));
    }

    #[test]
    fn the_atmosphere_moves_heat_without_making_any() {
        let earth = body(1.0, 24.0, 288.0);
        let n = 1000;
        let mean_emitted = (0..n)
            .map(|i| {
                let latitude = -PI / 2.0 + (i as f64 + 0.5) * PI / n as f64;
                earth.surface_temperature(latitude).powi(4) * latitude.cos()
            })
            .sum::<f64>()
            * PI
            / n as f64
            / 2.0;
        assert!((mean_emitted / 288f64.powi(4) - 1.0).abs() < 1e-3);
    }

    fn tiles() -> TileMap {
        TileMap::new(crate::render::icosphere::generate(2).tile_tris)
    }

    #[test]
    fn each_tile_center_finds_its_own_tile() {
        let map = tiles();
        for i in 0..map.tris.len() as u32 {
            assert_eq!(map.tile_at(map.tile_offset(i, 1.0)), Some(i));
        }
    }

    #[test]
    fn a_point_near_a_corner_finds_its_own_tile() {
        // Near a corner, the center of a different tile is sometimes nearer than the center of this tile.
        let map = tiles();
        for (i, tri) in map.tris.iter().enumerate() {
            let near_corner: Vec3 = tri.v0() * 0.9 + tri.v1() * 0.05 + tri.v2() * 0.05;
            assert_eq!(map.tile_at(near_corner.cast()), Some(i as u32), "tile {i}");
        }
    }

    #[test]
    fn a_body_with_no_tiles_has_no_tile_in_any_direction() {
        assert_eq!(TileMap::new(vec![]).tile_at(DVec3::z()), None);
    }

    #[test]
    fn a_tile_contains_its_own_center_but_not_the_far_side() {
        let map = TileMap::new(crate::render::icosphere::generate(2).tile_tris);
        for i in 0..map.tris.len() as u32 {
            let center = map.tile_offset(i, 1.0);
            assert!(map.contains(i, center));
            assert!(!map.contains(i, -center));
        }
    }

    #[test]
    fn a_body_turns_east_by_a_quarter_in_a_quarter_of_a_day() {
        let earth = body(1.0, 24.0, 288.0);
        let spin = earth.spin_at(EphemerisTime::epoch() + EphemerisTime::from_secs(6.0 * 3600.0));
        let east = vec3(0.0, 1.0, 0.0);
        assert!((spin.to_space(vec3(1.0, 0.0, 0.0)) - east).norm() < 1e-9);
        assert!((spin.to_body(east) - vec3(1.0, 0.0, 0.0)).norm() < 1e-9);
    }

    #[test]
    fn earths_equator_moves_at_about_465_meters_a_second() {
        let earth = body(1.0, 24.0, 288.0);
        let speed = earth.spin_rate() * METERS_PER_SECOND_PER_EARTH_RADII_PER_YEAR;
        assert!((460.0..470.0).contains(&speed));
    }

    fn sized(radius: f64) -> Option<TileClass> {
        Body {
            body_radius: radius,
            ..body(1.0, 24.0, 288.0)
        }
        .tile_class()
    }

    #[test]
    fn earth_and_larger_get_the_finest_tiles_and_each_halving_of_the_radius_splits_once_less() {
        assert_eq!(sized(1.5), Some(TileClass(TileClass::FINEST)));
        assert_eq!(sized(1.0), Some(TileClass(3)));
        assert_eq!(sized(0.532), Some(TileClass(2)));
        assert_eq!(sized(0.273), Some(TileClass(2)));
        assert_eq!(sized(0.245), Some(TileClass(1)));
        assert_eq!(sized(0.074), Some(TileClass(0)));
    }

    #[test]
    fn tiles_stay_within_four_times_in_area_from_the_coarsest_bodies_up_to_earth() {
        let area = |radius: f64| {
            let splits = sized(radius).expect("rocky bodies have tiles").0;
            radius * radius / 4f64.powi(splits as i32)
        };
        let areas: Vec<f64> = (14..=106).map(|i| area(i as f64 / 100.0)).collect();
        let most = areas.iter().copied().fold(0.0, f64::max);
        let least = areas.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(most / least < 4.0);
    }
}
