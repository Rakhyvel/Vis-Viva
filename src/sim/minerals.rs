#![allow(dead_code)]

/// Percent of the volume that metal grains need to have continuity
const PERCOLATION: f64 = 0.29;

/// Wavelengths, in um, of the absorption bands in `SpectralSignature::band_depths`
pub const BANDS_UM: [f64; 3] = [1.0, 2.0, 3.0];
/// Wavelengths, in um, of RGB light in `SpectralSignature::reflectance`
pub const VISIBLE_UM: [f64; 3] = [0.7, 0.55, 0.45];

/// How much light the outer face of a grain reflects before any goes in
const SURFACE_REFLECTION: f64 = 0.09;
/// The size, in um, of the grains of the powders whose reflectance is in `SpectralSignature`
const LIBRARY_GRAIN_UM: f64 = 100.0;
/// How much light the rims of a fully weathered grain soak up
const RIM_DARKENING: f64 = 1.5;
/// How much more light the rims soak up at 0.55 um for each unit of the mass share of iron in the layer
const IRON_DARKENING: f64 = 9.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    H,
    O,
    Na,
    Mg,
    Al,
    Si,
    Cl,
    K,
    Ca,
    Ti,
    Fe,
    Ni,
    Th,
}

impl Element {
    pub const ALL: [Element; 13] = [
        Element::H,
        Element::O,
        Element::Na,
        Element::Mg,
        Element::Al,
        Element::Si,
        Element::Cl,
        Element::K,
        Element::Ca,
        Element::Ti,
        Element::Fe,
        Element::Ni,
        Element::Th,
    ];

    pub fn atomic_mass(self) -> f64 {
        match self {
            Element::H => 1.008,
            Element::O => 15.999,
            Element::Na => 22.990,
            Element::Mg => 24.305,
            Element::Al => 26.982,
            Element::Si => 28.085,
            Element::Cl => 35.45,
            Element::K => 39.098,
            Element::Ca => 40.078,
            Element::Ti => 47.867,
            Element::Fe => 55.845,
            Element::Ni => 58.693,
            Element::Th => 232.04,
        }
    }

    /// Gives the place of the element in `Element::ALL`
    fn index(self) -> usize {
        Element::ALL
            .iter()
            .position(|&e| e == self)
            .expect("Element::ALL holds every element")
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElementalComposition([f64; Element::ALL.len()]);

impl ElementalComposition {
    pub fn from_formula(atoms: &[(Element, f64)]) -> Self {
        // add up the masses for each element in one formula unit
        let mut masses = [0.0; Element::ALL.len()];
        for &(element, count) in atoms {
            masses[element.index()] += count * element.atomic_mass();
        }

        // divide by the mass of the formula unit, so shares add up to 1
        let total: f64 = masses.iter().sum();
        Self(masses.map(|mass| mass / total))
    }

    /// Amend the composition with trace elements
    pub fn with_traces(self, traces: &[(Element, f64)]) -> Self {
        let added: f64 = traces.iter().map(|(_, share)| share).sum();
        let mut shares = self.0.map(|share| share * (1.0 - added));
        for &(element, share) in traces {
            shares[element.index()] += share
        }
        Self(shares)
    }

    /// How much mass of the elemental composition `element` takes up
    pub fn share(&self, element: Element) -> f64 {
        self.0[element.index()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralSignature {
    /// how much light is reflected in RGB at, at 0.7, 0.55 and 0.45 um
    pub reflectance: [f64; 3],
    /// how deep the absorption band at each of `BANDS_UM` is
    pub band_depths: [f64; 3],
}

/// how a mineral holds off and soaks up radio waves
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dielectric {
    /// real relative permitivity, how much a wave slows down and reflects at a boundary
    pub permittivity: f64,
    /// how much of the wave the mineral soaks up in each cycle, apart from what its electrical conductivity adds
    pub loss_tangent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Magnetic {
    /// The volume magnetic susceptibility
    pub susceptibility: f64,
    /// The electrical conductivity in S/m
    pub conductivity: f64,
    /// How strongly it keeps the field that it cooled in
    pub remanence: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MineralProperties {
    /// Density of a solid grain without pores, g/cm^3
    pub density: f64,
    pub elements: ElementalComposition,
    pub spectrum: SpectralSignature,
    /// How the mineral holds off radio waves, or None if it reflects them all
    pub dielectric: Option<Dielectric>,
    pub magnetic: Magnetic,
    /// how well heat flows through a solid grain, in W/m/K, at about 0 C
    pub thermal_conductivity: f64,
    /// how much heat warms each kg of the mineral by 1 K, in J/kg/K, at about 0 C
    pub specific_heat: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mineral {
    /// Fo90, the olivine of the upper mantle of Earth, as in the San Carlos samples
    Olivine,
    /// En80, the low-calcium pyroxene of lunar highland norite
    Orthopyroxene,
    /// Wo30 En40 Fs30, the iron-rich high-calcium pyroxene of mare basalt
    Augite,
    /// An95, the calcium-rich feldspar of the lunar highlands
    Plagioclase,
    Orthoclase,
    Quartz,
    Ilmenite,
    Hematite,
    Magnetite,
    /// A clay that forms where water weathers rock, as montmorillonite with no water between its layers
    Smectite,
    WaterIce,
    /// Water with 3.5% salt by mass, like earth sea water
    Brine,
    /// Kamacite, the iron metal with 7% nickel found in iron meteorites
    IronNickel,
}

impl Mineral {
    pub const ALL: [Mineral; 13] = [
        Mineral::Olivine,
        Mineral::Orthopyroxene,
        Mineral::Augite,
        Mineral::Plagioclase,
        Mineral::Orthoclase,
        Mineral::Quartz,
        Mineral::Ilmenite,
        Mineral::Hematite,
        Mineral::Magnetite,
        Mineral::Smectite,
        Mineral::WaterIce,
        Mineral::Brine,
        Mineral::IronNickel,
    ];

    /// Densities and formulas are from the Handbook of Minerology (Anthony et al)
    /// Spectra are read off the USGS spectral library (Kokaly et al 2017) and RELAB
    /// Permitivities are from Oloheft (1979) and Ulaby et al (1990)
    /// Susceptibilities are from Hunt, Moskowitz and Banerjee (1995)
    /// Thermal conductivities are from Horai (1971) and Clauser and Huenges (1995).
    /// Electrical conductivities are at room temp and only to an order of magnitude
    /// Specific heats are from Robie and Hemingway (1995)
    pub fn properties(self) -> MineralProperties {
        use Element::*;
        match self {
            Mineral::Olivine => MineralProperties {
                density: 3.33,
                elements: ElementalComposition::from_formula(&[
                    (Mg, 1.8),
                    (Fe, 0.2),
                    (Si, 1.0),
                    (O, 4.0),
                ]),
                spectrum: SpectralSignature {
                    reflectance: [0.40, 0.42, 0.30],
                    // a broad iron band near 1.05 um, and none at 2 um, unlike pyroxene
                    band_depths: [0.50, 0.0, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 7.2,
                    loss_tangent: 0.005,
                }),
                magnetic: Magnetic {
                    susceptibility: 1.0e-3,
                    conductivity: 1e-10,
                    remanence: 0.0,
                },
                thermal_conductivity: 5.1,
                specific_heat: 830.0,
            },
            Mineral::Orthopyroxene => MineralProperties {
                density: 3.35,
                elements: ElementalComposition::from_formula(&[
                    (Mg, 0.8),
                    (Fe, 0.2),
                    (Si, 1.0),
                    (O, 3.0),
                ])
                .with_traces(&[(Th, 0.1e-6)]),
                spectrum: SpectralSignature {
                    reflectance: [0.30, 0.28, 0.22],
                    // iron bands at 0.9 and 1.9 um
                    band_depths: [0.40, 0.30, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 7.5,
                    loss_tangent: 0.005,
                }),
                magnetic: Magnetic {
                    susceptibility: 1.5e-3,
                    conductivity: 1e-10,
                    remanence: 0.0,
                },
                thermal_conductivity: 4.3,
                specific_heat: 790.0,
            },
            Mineral::Augite => MineralProperties {
                density: 3.40,
                elements: ElementalComposition::from_formula(&[
                    (Ca, 0.3),
                    (Mg, 0.4),
                    (Fe, 0.3),
                    (Si, 1.0),
                    (O, 3.0),
                ])
                .with_traces(&[(K, 500e-6), (Th, 0.5e-6)]),
                spectrum: SpectralSignature {
                    reflectance: [0.20, 0.18, 0.14],
                    // more calcium moves the bands out to about 1.0 and 2.3 um
                    band_depths: [0.30, 0.25, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 8.0,
                    loss_tangent: 0.01,
                }),
                magnetic: Magnetic {
                    susceptibility: 2.5e-3,
                    conductivity: 1e-10,
                    remanence: 0.0,
                },
                thermal_conductivity: 4.0,
                specific_heat: 750.0,
            },
            Mineral::Plagioclase => MineralProperties {
                density: 2.75,
                elements: ElementalComposition::from_formula(&[
                    (Ca, 0.95),
                    (Na, 0.05),
                    (Al, 1.95),
                    (Si, 2.05),
                    (O, 8.0),
                ])
                .with_traces(&[(K, 700e-6), (Th, 0.1e-6)]),
                spectrum: SpectralSignature {
                    reflectance: [0.75, 0.74, 0.70],
                    // a weak band near 1.25 um from traces of iron that the formula leaves out
                    band_depths: [0.05, 0.0, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 7.0,
                    loss_tangent: 0.002,
                }),
                magnetic: Magnetic {
                    susceptibility: -1.4e-5,
                    conductivity: 1e-12,
                    remanence: 0.0,
                },
                thermal_conductivity: 1.7,
                specific_heat: 760.0,
            },
            Mineral::Orthoclase => MineralProperties {
                density: 2.56,
                elements: ElementalComposition::from_formula(&[
                    (K, 1.0),
                    (Al, 1.0),
                    (Si, 3.0),
                    (O, 8.0),
                ])
                // the zircon and monazite of granite holds most of its Th, and grow with its K-feldspar
                .with_traces(&[(Th, 25e-6)]),
                spectrum: SpectralSignature {
                    reflectance: [0.80, 0.78, 0.72],
                    band_depths: [0.0, 0.0, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 5.6,
                    loss_tangent: 0.002,
                }),
                magnetic: Magnetic {
                    susceptibility: -1.3e-5,
                    conductivity: 1e-12,
                    remanence: 0.0,
                },
                thermal_conductivity: 2.3,
                specific_heat: 730.0,
            },
            Mineral::Quartz => MineralProperties {
                density: 2.65,
                elements: ElementalComposition::from_formula(&[(Si, 1.0), (O, 2.0)]),
                spectrum: SpectralSignature {
                    reflectance: [0.85, 0.85, 0.83],
                    band_depths: [0.0, 0.0, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 4.5,
                    loss_tangent: 0.0005,
                }),
                magnetic: Magnetic {
                    susceptibility: -1.5e-5,
                    conductivity: 1e-12,
                    remanence: 0.0,
                },
                thermal_conductivity: 7.7,
                specific_heat: 740.0,
            },
            Mineral::Ilmenite => MineralProperties {
                density: 4.72,
                elements: ElementalComposition::from_formula(&[(Fe, 1.0), (Ti, 1.0), (O, 3.0)]),
                spectrum: SpectralSignature {
                    // opaque, so it has no bands, and a little bluer than grey
                    reflectance: [0.07, 0.07, 0.075],
                    band_depths: [0.0, 0.0, 0.0],
                },
                // not sure about these as much
                dielectric: Some(Dielectric {
                    permittivity: 30.0,
                    loss_tangent: 0.15,
                }),
                magnetic: Magnetic {
                    susceptibility: 4e-3,
                    conductivity: 1.0,
                    remanence: 0.0, // only order into a magnet below 57 (Ishikawa and Akimoto 1957)
                },
                thermal_conductivity: 2.4,
                specific_heat: 660.0,
            },
            Mineral::Hematite => MineralProperties {
                density: 5.26,
                elements: ElementalComposition::from_formula(&[(Fe, 2.0), (O, 3.0)]),
                spectrum: SpectralSignature {
                    reflectance: [0.30, 0.10, 0.06],
                    // a band at 0.86 um from ferric iron, which counts as the 1 um band
                    band_depths: [0.30, 0.0, 0.0],
                },
                dielectric: Some(Dielectric {
                    permittivity: 25.0,
                    loss_tangent: 0.1,
                }),
                magnetic: Magnetic {
                    susceptibility: 6e-3,
                    conductivity: 1e-2,
                    remanence: 1.0,
                },
                thermal_conductivity: 11.3,
                specific_heat: 650.0,
            },
            Mineral::Magnetite => MineralProperties {
                density: 5.18,
                elements: ElementalComposition::from_formula(&[(Fe, 3.0), (O, 4.0)]),
                spectrum: SpectralSignature {
                    reflectance: [0.05, 0.05, 0.05],
                    band_depths: [0.0, 0.0, 0.0],
                },
                // it conducts almost like a metal
                dielectric: None,
                magnetic: Magnetic {
                    susceptibility: 3.0,
                    conductivity: 2e4,
                    remanence: 3.0,
                },
                thermal_conductivity: 5.1,
                specific_heat: 650.0,
            },
            Mineral::Smectite => MineralProperties {
                density: 2.35,
                elements: ElementalComposition::from_formula(&[
                    (Na, 0.33),
                    (Al, 1.67),
                    (Mg, 0.33),
                    (Si, 4.0),
                    (O, 12.0),
                    (H, 2.0),
                ]),
                spectrum: SpectralSignature {
                    reflectance: [0.60, 0.58, 0.50],
                    // water bound in the clay absorbs at 1.9 and 3 um
                    band_depths: [0.02, 0.15, 0.60],
                },
                dielectric: Some(Dielectric {
                    permittivity: 6.0,
                    loss_tangent: 0.05,
                }),
                magnetic: Magnetic {
                    susceptibility: 3e-4,
                    conductivity: 1e-4,
                    remanence: 0.0,
                },
                thermal_conductivity: 1.9,
                specific_heat: 800.0,
            },
            Mineral::WaterIce => MineralProperties {
                // at 0 C, and about 0.93 near 100 K
                density: 0.917,
                elements: ElementalComposition::from_formula(&[(H, 2.0), (O, 1.0)]),
                spectrum: SpectralSignature {
                    reflectance: [0.95, 0.95, 0.96],
                    band_depths: [0.05, 0.60, 0.95],
                },
                dielectric: Some(Dielectric {
                    permittivity: 3.15,
                    loss_tangent: 1e-4,
                }),
                magnetic: Magnetic {
                    susceptibility: -9e-6,
                    conductivity: 1e-6,
                    remanence: 0.0,
                },
                // at 0 C, and it rises in the cold, as about 567 / T, to 5.7 near 100 K
                thermal_conductivity: 2.2,
                specific_heat: 2050.0,
            },
            Mineral::Brine => MineralProperties {
                density: 1.025,
                // 0.0112 NaCl for each H2O gives 3.5% salt by mass
                elements: ElementalComposition::from_formula(&[
                    (H, 2.0),
                    (O, 1.0),
                    (Na, 0.0112),
                    (Cl, 0.0112),
                ]),
                spectrum: SpectralSignature {
                    // deep water absorbs almost all the light that gets into it
                    reflectance: [0.04, 0.05, 0.06],
                    band_depths: [0.10, 0.80, 1.0],
                },
                // the loss of brine comes from its conductivity, not the loss tangent
                dielectric: Some(Dielectric {
                    permittivity: 80.0,
                    loss_tangent: 0.001,
                }),
                magnetic: Magnetic {
                    susceptibility: -9e-6,
                    conductivity: 3.0,
                    remanence: 0.0,
                },
                thermal_conductivity: 0.56,
                specific_heat: 3900.0,
            },
            Mineral::IronNickel => MineralProperties {
                density: 7.9,
                elements: ElementalComposition::from_formula(&[(Fe, 0.93), (Ni, 0.07)]),
                spectrum: SpectralSignature {
                    reflectance: [0.30, 0.27, 0.24],
                    band_depths: [0.0, 0.0, 0.0],
                },
                dielectric: None,
                // ferromagnetic only when colder than its Curie point at about 750 C, so not in a hot core
                magnetic: Magnetic {
                    susceptibility: 1000.0,
                    conductivity: 1e7,
                    remanence: 3.0,
                },
                thermal_conductivity: 30.0,
                specific_heat: 450.0,
            },
        }
    }
}

/// What each geome is made of
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeomeRecipe {
    /// Each mineral with its percentage of the mass of the solid grains, add up to 1
    pub minerals: &'static [(Mineral, f64)],
    /// Percent of the volume of the layer that is empty space between the grains
    pub porosity: f64,
    pub grain_size_um: f64,
    /// how big loose pieces of the layer are, in m, or None for solid rock
    pub clast_size_m: Option<f64>,
    /// 0 for fresh, 1 for mature
    pub weathering: f64,
    /// How deep the layer goes, in meters
    pub thickness_m: f64,
}

/// The properties of a whole layer, mixed from the properties of its minerals
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bulk {
    pub density: f64,
    pub elements: ElementalComposition,
    pub dielectric: Option<Dielectric>,
    pub magnetic: Magnetic,
    pub thermal_conductivity: f64,
    pub specific_heat: f64,
}

impl GeomeRecipe {
    /// Get the bulk properties of the whole layer based on the individual minerals
    pub fn bulk(&self) -> Bulk {
        let total: f64 = self.minerals.iter().map(|(_, share)| share).sum();
        assert!(
            (total - 1.0).abs() < 1e-9,
            "the mass share of a recipe adds up to 1"
        );
        let minerals: Vec<(MineralProperties, f64)> = self
            .minerals
            .iter()
            .map(|&(mineral, share)| (mineral.properties(), share))
            .collect();

        // get the volume of the minerals
        let volume_per_gram: f64 = minerals
            .iter()
            .map(|(min_prop, share)| share / min_prop.density)
            .sum();
        let grain_density = 1.0 / volume_per_gram;
        let volumes: Vec<(MineralProperties, f64)> = minerals
            .iter()
            .map(|&(min_prop, share)| (min_prop, share / min_prop.density / volume_per_gram))
            .collect();

        // add up the elemental masses from each mineral
        let mut elements = [0.0; Element::ALL.len()];
        for (min_prop, share) in &minerals {
            for (total, element) in elements.iter_mut().zip(Element::ALL) {
                *total += share * min_prop.elements.share(element);
            }
        }

        // add up the magnetic suscepitiblity by volume, without the pore
        let susceptibility: f64 = volumes
            .iter()
            .map(|(min_prop, vol)| vol * min_prop.magnetic.susceptibility)
            .sum::<f64>()
            * (1.0 - self.porosity);

        let remanence: f64 = volumes
            .iter()
            .map(|(min_prop, vol)| vol * min_prop.magnetic.remanence)
            .sum::<f64>()
            * (1.0 - self.porosity);

        Bulk {
            density: grain_density * (1.0 - self.porosity),
            elements: ElementalComposition(elements),
            dielectric: self.dielectric(&volumes),
            magnetic: Magnetic {
                susceptibility,
                conductivity: geometric_mean(&volumes, |min_prop| min_prop.magnetic.conductivity),
                remanence,
            },
            thermal_conductivity: geometric_mean(&volumes, |min_prop| {
                min_prop.thermal_conductivity
            }),
            specific_heat: minerals
                .iter()
                .map(|(min_prop, share)| share * min_prop.specific_heat)
                .sum(),
        }
    }

    /// how well heat flows through the whole layer, with its pores, in W/m/K
    pub fn conductivity(&self) -> f64 {
        // the share of the solid conductivity that crosses the contacts of loose pieces
        const CONTACT: f64 = 5e-4;
        // the temp in K that the light between the pieces radiates
        const RADIATING_K: f64 = 250.0;
        const STEFAN_BOLTZMAN: f64 = 5.670e-8;

        let solid = self.bulk().thermal_conductivity;
        let p = self.porosity;
        match self.clast_size_m {
            None => solid * 2.0 * (1.0 - p) / (2.0 + p),
            Some(size) => {
                let light = 8.0 * STEFAN_BOLTZMAN * RADIATING_K.powi(3) * size * p / (1.0 - p);
                solid * CONTACT + light
            }
        }
    }

    pub fn thermal_inertia(&self) -> f64 {
        let bulk = self.bulk();
        (self.conductivity() * bulk.density * 1000.0 * bulk.specific_heat).sqrt()
    }

    /// Get the dielectric properties of the minerals, or None if they're metallic enough
    fn dielectric(&self, volumes: &[(MineralProperties, f64)]) -> Option<Dielectric> {
        // sum up the volume of metallic minerals, without pore volume
        let metal_volume: f64 = volumes
            .iter()
            .filter(|(min_prop, _)| min_prop.dielectric.is_none())
            .map(|(_, vol)| vol)
            .sum::<f64>()
            * (1.0 - self.porosity);
        if metal_volume >= PERCOLATION {
            // enough metal that the grains touch, and there's continuity
            return None;
        }

        // the starting refractive index and dielectric loss, for the pores
        let solid = 1.0 - self.porosity;
        let mut index = self.porosity / (1.0 - metal_volume);
        let mut loss = 0.0;
        // add up the refractive index and loss over the non-metallic minerals
        for (min_prop, vol) in volumes {
            let Some(dielectric) = min_prop.dielectric else {
                continue;
            };

            let mineral_vol_share = vol * solid / (1.0 - metal_volume);
            let root = dielectric.permittivity.sqrt();
            index += mineral_vol_share * root;
            loss += mineral_vol_share * root * dielectric.loss_tangent / 2.0;
        }

        // square the index to get back to the permitivity, and then add the metal grains
        Some(Dielectric {
            permittivity: index.powi(2) * (1.0 + 2.0 * metal_volume) / (1.0 - metal_volume),
            loss_tangent: 2.0 * loss / index,
        })
    }
}

/// How a grain scatters light
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spectrum {
    /// The single scattering albedo at each of `VISIBLE_UM`
    pub albedo: [f64; 3],
    /// How deep the absorption band at each `BANDS_UM` is, as a share of the light around it
    pub band_depths: [f64; 3],
}

impl GeomeRecipe {
    pub fn spectrum(&self) -> Spectrum {
        assert!(
            self.grain_size_um > 0.0,
            "only a layer of grains scatters light back"
        );

        let iron_mass = self.bulk().elements.share(Element::Fe);
        let rims = |wavelength_um: f64| {
            // how much darkening is caused due to weathering
            self.weathering * (RIM_DARKENING + IRON_DARKENING * iron_mass * 0.55 / wavelength_um)
        };

        // get the volume of each mineral
        let volume_per_gram: f64 = self
            .minerals
            .iter()
            .map(|&(mineral, share)| share / mineral.properties().density)
            .sum();
        let volumes: Vec<(SpectralSignature, f64)> = self
            .minerals
            .iter()
            .map(|&(mineral, share)| {
                let p = mineral.properties();
                (p.spectrum, share / p.density / volume_per_gram)
            })
            .collect();

        // calculate the combined reflectance of each mineral
        let combined_reflectance =
            |of: &dyn Fn(&SpectralSignature) -> f64, wavelength_um: f64| -> f64 {
                volumes
                    .iter()
                    .map(|(spectrum, volume)| {
                        let w = grain_albedo(of(spectrum), self.grain_size_um, rims(wavelength_um));
                        volume * w
                    })
                    .sum()
            };

        let albedo =
            std::array::from_fn(|c| combined_reflectance(&|s| s.reflectance[c], VISIBLE_UM[c]));
        let band_depths = std::array::from_fn(|b| {
            // the light just outside each band, which the red reflectance stands in for
            let around = combined_reflectance(&|s| s.reflectance[0], BANDS_UM[b]);
            let inside = combined_reflectance(
                &|s| s.reflectance[0] * (1.0 - s.band_depths[b]),
                BANDS_UM[b],
            );
            1.0 - reflectance(inside) / reflectance(around)
        });

        Spectrum {
            albedo,
            band_depths,
        }
    }
}

/// How much light a deep layer of grains reflects, given its single scatter albedo `w`
pub fn reflectance(w: f64) -> f64 {
    let g = (1.0 - w).sqrt();
    (1.0 - g) / (1.0 + g)
}

fn single_scattering_albedo(reflectance: f64) -> f64 {
    1.0 - ((1.0 - reflectance) / (1.0 + reflectance)).powi(2)
}

fn grain_albedo(reflectance: f64, size_um: f64, rims: f64) -> f64 {
    let w = single_scattering_albedo(reflectance);
    assert!(
        w > SURFACE_REFLECTION,
        "a grain sends back at least the light that its outer face reflects"
    );
    let through = (w - SURFACE_REFLECTION) / (1.0 - SURFACE_REFLECTION);
    let through = through.powf(size_um / LIBRARY_GRAIN_UM) * (-rims).exp();
    SURFACE_REFLECTION + (1.0 - SURFACE_REFLECTION) * through
}

fn geometric_mean(
    volumes: &[(MineralProperties, f64)],
    of: impl Fn(&MineralProperties) -> f64,
) -> f64 {
    volumes
        .iter()
        .map(|(min_prop, vol)| vol * of(min_prop).ln())
        .sum::<f64>()
        .exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shares_of_the_elements_of_every_mineral_add_up_to_one() {
        for mineral in Mineral::ALL {
            let elements = mineral.properties().elements;
            let total: f64 = Element::ALL.iter().map(|&e| elements.share(e)).sum();
            assert!((total - 1.0).abs() < 1e-12, "{mineral:?}");
        }
    }

    #[test]
    fn hydrogen_is_a_ninth_of_the_mass_of_water() {
        let ice = Mineral::WaterIce.properties().elements;
        assert!((ice.share(Element::H) - 0.1119).abs() < 1e-4);
    }

    #[test]
    fn ilmenite_is_almost_a_third_titanium_by_mass() {
        let ilmenite = Mineral::Ilmenite.properties().elements;
        assert!((ilmenite.share(Element::Ti) - 0.3155).abs() < 1e-3);
    }

    #[test]
    fn the_brine_is_as_salty_as_the_seas_of_earth() {
        let brine = Mineral::Brine.properties().elements;
        let salt = brine.share(Element::Na) + brine.share(Element::Cl);
        assert!((salt - 0.035).abs() < 1e-3);
    }

    #[test]
    fn only_minerals_that_hold_hydrogen_have_a_band_at_3_um() {
        for mineral in Mineral::ALL {
            let properties = mineral.properties();
            let wet = properties.elements.share(Element::H) > 0.0;
            assert_eq!(wet, properties.spectrum.band_depths[2] > 0.1, "{mineral:?}");
        }
    }

    #[test]
    fn a_deep_band_at_1_um_needs_iron() {
        for mineral in Mineral::ALL {
            let properties = mineral.properties();
            if properties.spectrum.band_depths[0] > 0.1 {
                assert!(properties.elements.share(Element::Fe) > 0.0, "{mineral:?}");
            }
        }
    }

    #[test]
    fn ice_slows_radio_waves_as_much_as_real_ice() {
        let ice = Mineral::WaterIce.properties().dielectric.unwrap();
        // 3.15 from Matsuoka et al. (1997), from 0 C to well below
        assert!((3.1..3.2).contains(&ice.permittivity));
    }

    #[test]
    fn brine_conducts_at_least_a_million_times_better_than_any_silicate() {
        let brine = Mineral::Brine.properties().magnetic.conductivity;
        for mineral in [
            Mineral::Olivine,
            Mineral::Orthopyroxene,
            Mineral::Augite,
            Mineral::Plagioclase,
            Mineral::Orthoclase,
            Mineral::Quartz,
        ] {
            assert!(brine > 1e6 * mineral.properties().magnetic.conductivity);
        }
    }

    /// Make a recipe of the minerals with no pores
    fn solid(minerals: &'static [(Mineral, f64)], porosity: f64) -> GeomeRecipe {
        GeomeRecipe {
            minerals,
            porosity,
            grain_size_um: LIBRARY_GRAIN_UM,
            weathering: 0.0,
            thickness_m: 1.0,
            clast_size_m: None,
        }
    }

    #[test]
    fn a_layer_of_one_mineral_with_no_pores_is_like_that_mineral() {
        let bulk = solid(&[(Mineral::Quartz, 1.0)], 0.0).bulk();
        let quartz = Mineral::Quartz.properties();
        assert!((bulk.density - quartz.density).abs() < 1e-12);
        let dielectric = bulk.dielectric.unwrap();
        assert!((dielectric.permittivity - 4.5).abs() < 1e-12);
        assert!((dielectric.loss_tangent - 0.0005).abs() < 1e-12);
        assert!((bulk.thermal_conductivity - quartz.thermal_conductivity).abs() < 1e-12);
    }

    #[test]
    fn the_grains_of_a_mix_are_as_dense_as_their_mass_over_their_volume() {
        // 0.5 g of ice fills 0.545 cm^3, and 0.5 g of quartz fills 0.189 cm^3
        let bulk = solid(&[(Mineral::WaterIce, 0.5), (Mineral::Quartz, 0.5)], 0.0).bulk();
        assert!((bulk.density - 1.0 / (0.5 / 0.917 + 0.5 / 2.65)).abs() < 1e-12);
    }

    #[test]
    fn pores_count_as_vacuum() {
        let bulk = solid(&[(Mineral::Quartz, 1.0)], 0.5).bulk();
        assert!((bulk.density - 2.65 / 2.0).abs() < 1e-12);
        // half vacuum, with an index of 1, and half quartz, with an index of sqrt(4.5)
        let index: f64 = 0.5 + 0.5 * 4.5f64.sqrt();
        let dielectric = bulk.dielectric.unwrap();
        assert!((dielectric.permittivity - index.powi(2)).abs() < 1e-12);
    }

    #[test]
    fn metal_grains_slow_radio_waves_until_they_touch_and_reflect_them() {
        let clean = solid(&[(Mineral::Olivine, 1.0)], 0.0)
            .bulk()
            .dielectric
            .unwrap();
        let speckled = solid(&[(Mineral::Olivine, 0.9), (Mineral::IronNickel, 0.1)], 0.0)
            .bulk()
            .dielectric
            .unwrap();
        assert!(speckled.permittivity > clean.permittivity);
        let metal = solid(&[(Mineral::Olivine, 0.3), (Mineral::IronNickel, 0.7)], 0.0).bulk();
        assert_eq!(metal.dielectric, None);
    }

    #[test]
    fn reflectance_and_single_scattering_albedo_undo_each_other() {
        for r in [0.05, 0.3, 0.9] {
            assert!((reflectance(single_scattering_albedo(r)) - r).abs() < 1e-12);
        }
    }

    #[test]
    fn a_fresh_layer_of_library_powder_has_the_spectrum_of_its_mineral() {
        let spectrum = solid(&[(Mineral::Olivine, 1.0)], 0.0).spectrum();
        let olivine = Mineral::Olivine.properties().spectrum;
        for (w, r) in spectrum.albedo.iter().zip(olivine.reflectance) {
            assert!((reflectance(*w) - r).abs() < 1e-12);
        }
        for (a, b) in spectrum.band_depths.iter().zip(olivine.band_depths) {
            assert!((a - b).abs() < 1e-12);
        }
    }

    #[test]
    fn a_little_dark_ilmenite_darkens_a_mix_far_more_than_its_share() {
        let mix = solid(
            &[(Mineral::Plagioclase, 0.9), (Mineral::Ilmenite, 0.1)],
            0.0,
        );
        let plagioclase = Mineral::Plagioclase.properties().spectrum.reflectance[1];
        let ilmenite = Mineral::Ilmenite.properties().spectrum.reflectance[1];
        // the ilmenite is 6% of the volume
        let linear = 0.94 * plagioclase + 0.06 * ilmenite;
        assert!(reflectance(mix.spectrum().albedo[1]) < linear - 0.05);
    }

    #[test]
    fn bigger_grains_are_darker_and_show_deeper_bands() {
        let fine = solid(&[(Mineral::Orthopyroxene, 1.0)], 0.0);
        let coarse = GeomeRecipe {
            grain_size_um: 500.0,
            ..fine
        };
        assert!(coarse.spectrum().albedo[1] < fine.spectrum().albedo[1]);
        assert!(coarse.spectrum().band_depths[0] > fine.spectrum().band_depths[0]);
    }

    #[test]
    fn weathering_darkens_and_reddens_and_makes_the_bands_less_deep() {
        let fresh = solid(&[(Mineral::Orthopyroxene, 1.0)], 0.0);
        let mature = GeomeRecipe {
            weathering: 1.0,
            ..fresh
        }
        .spectrum();
        let fresh = fresh.spectrum();
        let redness = |s: Spectrum| s.albedo[0] / s.albedo[2];
        assert!(mature.albedo[1] < fresh.albedo[1]);
        assert!(redness(mature) > redness(fresh));
        assert!(mature.band_depths[0] < fresh.band_depths[0]);
    }

    #[test]
    #[should_panic(expected = "adds up to 1")]
    fn a_recipe_whose_shares_do_not_add_up_to_one_is_a_bug() {
        solid(&[(Mineral::Quartz, 0.5)], 0.0).bulk();
    }

    #[test]
    fn solid_rock_holds_heat_like_rock_and_loose_dust_a_fortieth_as_well() {
        let rock = solid(&[(Mineral::Plagioclase, 1.0)], 0.05);
        let dust = GeomeRecipe {
            porosity: 0.5,
            clast_size_m: Some(70e-6),
            ..rock
        };
        assert!(rock.thermal_inertia() > 40.0 * dust.thermal_inertia());
    }

    #[test]
    fn the_heat_of_a_mix_adds_up_by_mass() {
        let bulk = solid(&[(Mineral::WaterIce, 0.5), (Mineral::Quartz, 0.5)], 0.0).bulk();
        assert!((bulk.specific_heat - (2050.0 + 740.0) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn traces_take_their_share_of_the_mass_and_scale_the_rest_down() {
        let quartz = ElementalComposition::from_formula(&[(Element::Si, 1.0), (Element::O, 2.0)]);
        let traced = quartz.with_traces(&[(Element::Th, 0.01)]);
        assert!((traced.share(Element::Th) - 0.01).abs() < 1e-15);
        assert!((traced.share(Element::Si) - 0.99 * quartz.share(Element::Si)).abs() < 1e-15);
    }
}
