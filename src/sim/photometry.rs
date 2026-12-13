use nalgebra_glm::DVec3;

/// Which way a grain scatters light, toward sun when negative
pub const ASYMMETRY: f64 = -0.25;
/// How much brighter a surface gets when the sun is right behind the viewer and every shadow hides
pub const SURGE: f64 = 1.0;
/// How wide the surge is around the point right behind the viewer
pub const SURGE_WIDTH: f64 = 0.06;

/// The angles between the sun, the viewer, and straight up
#[derive(Clone, Debug, Copy, PartialEq)]
pub struct Geometry {
    /// The cosine of the angle between the sun and straight up
    pub cos_incidence: f64,
    /// The cosine of the angle between the viewer and straight up
    pub cos_emission: f64,
    /// The cosine of the angle between the sun and the viewer
    pub cos_phase: f64,
}

impl Geometry {
    /// The view from straight above a spot, with the sun right behind the viewer
    pub const OVERHEAD: Geometry = Geometry {
        cos_incidence: 1.0,
        cos_emission: 1.0,
        cos_phase: 1.0,
    };

    pub fn new(up: DVec3, to_sun: DVec3, to_viewer: DVec3) -> Self {
        Self {
            cos_incidence: up.dot(&to_sun),
            cos_emission: up.dot(&to_viewer),
            cos_phase: to_sun.dot(&to_viewer),
        }
    }
}

pub fn radiance_factor(w: f64, geometry: Geometry) -> f64 {
    let Geometry {
        cos_incidence: mu0,
        cos_emission: mu,
        cos_phase,
    } = geometry;
    if mu0 <= 0.0 || mu <= 0.0 {
        return 0.0;
    }
    let cos_phase = cos_phase.clamp(-1.0, 1.0);

    // The light that bounces off one grain
    let spread = 1.0 + 2.0 * ASYMMETRY * cos_phase + ASYMMETRY * ASYMMETRY;
    let single = (1.0 - ASYMMETRY * ASYMMETRY) / (spread * spread.sqrt());
    let half_tan = ((1.0 - cos_phase) / (1.0 + cos_phase)).sqrt();
    let surge = SURGE / (1.0 + half_tan / SURGE_WIDTH);

    // The light that bounces between many grains (matters a lot for bright ice)
    let gamma = (1.0 - w).sqrt();
    let h = |x: f64| (1.0 + 2.0 * x) / (1.0 + 2.0 * gamma * x);

    w / 4.0 * mu0 / (mu0 + mu) * ((1.0 + surge) * single + h(mu0) * h(mu) - 1.0)
}

/// How bright a surface looks from straight above with the sun right behind the viewer
pub fn normal_albedo(w: f64) -> f64 {
    radiance_factor(w, Geometry::OVERHEAD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::geomes::{CrustGeome, GeomeStack, MantleGeome, SurfaceGeome};

    fn dusty(crust: CrustGeome) -> f64 {
        let stack = GeomeStack {
            surface: Some(SurfaceGeome::Regolith),
            crust,
            mantle: MantleGeome::Rock,
        };
        normal_albedo(stack.single_scattering_albedo())
    }

    #[test]
    fn dusty_maria_and_highlands_look_as_bright_as_the_moons() {
        assert!((0.05..0.10).contains(&dusty(CrustGeome::Mafic)));
        assert!((0.11..0.18).contains(&dusty(CrustGeome::Anorthositic)));
    }

    /// Gets how bright a spot looks at full phase, where `mu` goes from the edge of the disk to its middle
    fn full_phase(w: f64, mu: f64) -> f64 {
        let geometry = Geometry {
            cos_incidence: mu,
            cos_emission: mu,
            cos_phase: 1.0,
        };
        radiance_factor(w, geometry)
    }

    #[test]
    fn at_full_phase_dark_rock_looks_flat_but_ice_darkens_toward_the_edge() {
        assert!(full_phase(0.12, 0.1) / full_phase(0.12, 1.0) > 0.95);
        assert!(full_phase(0.84, 0.1) / full_phase(0.84, 1.0) < 0.8);
    }

    #[test]
    fn a_surface_gets_brighter_as_the_sun_moves_behind_the_viewer() {
        let at = |phase_deg: f64| {
            let geometry = Geometry {
                cos_incidence: 0.9,
                cos_emission: 0.9,
                cos_phase: phase_deg.to_radians().cos(),
            };
            radiance_factor(0.3, geometry)
        };
        assert!(at(0.0) > at(5.0));
        assert!(at(5.0) > at(30.0));
    }

    #[test]
    fn a_spot_in_the_dark_or_out_of_view_sends_nothing() {
        let dark = Geometry {
            cos_incidence: -0.1,
            cos_emission: 1.0,
            cos_phase: 0.0,
        };
        let hidden = Geometry {
            cos_incidence: 1.0,
            cos_emission: -0.1,
            cos_phase: 0.0,
        };
        assert_eq!(radiance_factor(0.5, dark), 0.0);
        assert_eq!(radiance_factor(0.5, hidden), 0.0);
    }
}
