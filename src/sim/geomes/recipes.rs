use crate::sim::{
    geomes::{CrustGeome, MantleGeome, SurfaceGeome},
    minerals::{GeomeRecipe, Mineral},
};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{geomes::GeomeStack, minerals::Element};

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
}
