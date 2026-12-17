use crate::sim::bodies::{Body, Category};

const JUPITER_MASS: f64 = 317.8; // [earth masses]
/// The thinnest pressure air can be
pub const THINNEST_BAR: f64 = 1e-3;

// TODO:
// - Ammonia
// - HydrogenSulfide
// - SulfurDioxide
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gas {
    Hydrogen,
    Helium,
    Methane,
    Nitrogen,
    CarbonDioxide,
    Water,
}
const NUM_GASSES: usize = 6;

impl Gas {
    pub const ALL: [Gas; NUM_GASSES] = [
        Gas::Hydrogen,
        Gas::Helium,
        Gas::Methane,
        Gas::Nitrogen,
        Gas::CarbonDioxide,
        Gas::Water,
    ];

    pub fn molar_mass(self) -> f64 {
        match self {
            Gas::Hydrogen => 2.016,
            Gas::Helium => 4.003,
            Gas::Methane => 16.04,
            Gas::Nitrogen => 28.01,
            Gas::CarbonDioxide => 44.01,
            Gas::Water => 18.015,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Gas::Hydrogen => "H2",
            Gas::Helium => "He",
            Gas::Methane => "CH4",
            Gas::Nitrogen => "N2",
            Gas::CarbonDioxide => "CO2",
            Gas::Water => "H2O",
        }
    }
}

// TODO:
// - Ammonium hydrosulfide
// - Iron
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clouds {
    None,
    Water,
    Ammonia,
    Methane,
    SulfuricAcid,
    Silicate, // hot!!!
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Haze {
    None,
    Dust,
    Tholin,
    Hydrocarbon,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Atmosphere {
    /// The share of the molecules each gas makes up, in the order of `Gas::ALL`, sums to 1.0
    pub mix: [f64; NUM_GASSES],
    pub temperature: f64,
    pub pressure: f64,
    /// fraction of the body that's covered by clouds
    pub cover: f64,
    pub clouds: Clouds, // TODO: stack of clouds?
    // TODO: Clouds pressure, which is different
    pub haze: Haze,
}

impl Atmosphere {
    pub fn of(body: &Body) -> Option<Self> {
        if body.atmos_pressure < THINNEST_BAR || body.category == Category::Star {
            return None;
        }
        let t_eq = body.equilibrium_temperature();
        Some(match body.category {
            Category::MiniNeptune | Category::GasGiant | Category::SuperGasGiant => {
                giant(t_eq, body.mass())
            }
            _ => rocky(t_eq, body.temperature, body.atmos_pressure),
        })
    }

    pub fn fraction(&self, gas: Gas) -> f64 {
        self.mix[gas as usize]
    }

    pub fn molar_mass(&self) -> f64 {
        Gas::ALL
            .iter()
            .map(|&gas| self.fraction(gas) * gas.molar_mass())
            .sum()
    }

    /// how far up the air thins out
    pub fn scale_height_km(&self, gravity: f64) -> f64 {
        const GAS_CONSTANT: f64 = 8.314; // J per mol per K
        GAS_CONSTANT * self.temperature / (self.molar_mass() / 1000.0 * gravity) / 1000.0
    }
}

pub fn giant(t_eq: f64, mass_earths: f64) -> Atmosphere {
    // estimated methane abundance in the solar system (Asplund et al 2009)
    const SOLAR_METHANE: f64 = 4.6e-4;
    // how much helium is inside a gas giant (von Zahn et al 1998)
    const GIANT_HELIUM: f64 = 0.136;
    // the max amount of methane a giant holds
    const MOST_METHANE: f64 = 0.04;
    // the warmth at which metal rich air hides its beauty under smog (Brande et al 2024)
    const HAZY_K: std::ops::Range<f64> = 500.0..800.0;
    // how metal-rich a giant (like GJ 436b) has to be to make thick smog (Knutson et al. 2014)
    const HAZY_METALS: f64 = 50.0;

    // smaller giants hold more heavier elements
    let enrichment = (4.0 * JUPITER_MASS / mass_earths).clamp(1.0, 100.0);
    // above 1000 K the carbon comes from (the colorless) CO rather than CH4
    let methane = if t_eq < 1000.0 {
        (enrichment * SOLAR_METHANE).min(MOST_METHANE)
    } else {
        0.0
    };
    // from Sudarsky, Burrows, and Pinto 2000
    // TODO: planets can have more than one kind of cloud!!
    let clouds = match t_eq {
        t if t < 80.0 => Clouds::Methane,
        t if t < 150.0 => Clouds::Ammonia,
        t if t < 300.0 => Clouds::Water,
        t if t < 1500.0 => Clouds::None,
        _ => Clouds::Silicate,
    };
    let pressure = match clouds {
        Clouds::Ammonia => 0.7,
        Clouds::Methane => 1.5,
        _ => 1.0,
    };
    let haze = if enrichment >= HAZY_METALS && HAZY_K.contains(&t_eq) {
        Haze::Hydrocarbon
    } else {
        Haze::None
    };
    Atmosphere {
        mix: mix_of(&[
            (Gas::Hydrogen, 1.0 - GIANT_HELIUM - methane),
            (Gas::Helium, GIANT_HELIUM),
            (Gas::Methane, methane),
        ]),
        temperature: 1.5 * t_eq,
        pressure,
        cover: 1.0,
        clouds,
        haze,
    }
}

// fist my bump
pub fn rocky(t_eq: f64, surface_k: f64, pressure_bar: f64) -> Atmosphere {
    use Gas::*;
    let (mix, clouds, haze) = if t_eq < 120.0 {
        // cold enough for methane (Titan-like)
        (
            mix_of(&[(Nitrogen, 0.95), (Methane, 0.05)]),
            Clouds::None,
            Haze::Tholin,
        )
    } else if surface_k > 500.0 {
        // runaway greenhouse, bakes the carbon out of rocks (Venus-like)
        (
            mix_of(&[(CarbonDioxide, 0.965), (Nitrogen, 0.035)]),
            Clouds::SulfuricAcid,
            Haze::None,
        )
    } else if pressure_bar < 0.1 {
        // thin air, mostly dusty (Mars-like)
        (
            mix_of(&[(CarbonDioxide, 0.95), (Nitrogen, 0.05)]),
            Clouds::None,
            Haze::Dust,
        )
    } else {
        let clouds = if (260.0..380.0).contains(&surface_k) {
            // weathering locks most of the CO2 in rocks (Earth)
            Clouds::Water
        } else {
            Clouds::None
        };
        let water = humidity(surface_k, pressure_bar);
        (
            mix_of(&[
                (Nitrogen, 0.97 * (1.0 - water)),
                (CarbonDioxide, 0.03 * (1.0 - water)),
                (Water, water),
            ]),
            clouds,
            Haze::None,
        )
    };
    let (pressure, cover) = match clouds {
        Clouds::SulfuricAcid => (0.04, 1.0),
        Clouds::Water => (pressure_bar, 0.67),
        _ => (pressure_bar, 0.0),
    };
    Atmosphere {
        mix,
        temperature: surface_k,
        pressure,
        cover,
        clouds,
        haze,
    }
}

/// concoct a mix of gases from their parts
fn mix_of(parts: &[(Gas, f64)]) -> [f64; NUM_GASSES] {
    let mut mix = [0.0; NUM_GASSES];
    for &(gas, share) in parts {
        mix[gas as usize] = share
    }
    mix
}

// TODO: divide by 4 for tiles in DENVER COLORADO! amiright
fn humidity(surface_k: f64, pressure_bar: f64) -> f64 {
    let celsius = surface_k - 273.15;
    let saturated = 6.112e-3 * (17.67 * celsius / (celsius + 243.5)).exp();
    (0.2 * saturated / pressure_bar).min(0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_keeps_nitrogen_air_under_water_clouds() {
        let air = rocky(255.0, 288.0, 1.0);
        assert!(air.fraction(Gas::Nitrogen) > 0.9);
        assert_eq!(air.clouds, Clouds::Water);
        // Measured about 8.5 km
        assert!((8.0..9.0).contains(&air.scale_height_km(9.81)));
    }

    #[test]
    fn mars_has_thin_carbon_dioxide_air_and_dust() {
        let air = rocky(206.0, 210.0, 0.006);
        assert!(air.fraction(Gas::CarbonDioxide) > 0.9);
        assert_eq!(air.haze, Haze::Dust);
        // Measured about 11 km
        assert!((10.0..12.0).contains(&air.scale_height_km(3.72)));
    }

    #[test]
    fn venus_bakes_into_carbon_dioxide_under_sulfuric_acid_clouds() {
        let air = rocky(300.0, 737.0, 92.0);
        assert!(air.fraction(Gas::CarbonDioxide) > 0.9);
        assert_eq!(air.clouds, Clouds::SulfuricAcid);
        // Measured about 16 km
        assert!((14.0..18.0).contains(&air.scale_height_km(8.87)));
    }

    #[test]
    fn titan_keeps_methane_and_makes_orange_smog() {
        let air = rocky(83.0, 94.0, 1.5);
        assert!(air.fraction(Gas::Methane) > 0.01);
        assert_eq!(air.haze, Haze::Tholin);
    }

    #[test]
    fn jupiter_is_hydrogen_and_helium_under_ammonia_clouds() {
        let air = giant(112.0, JUPITER_MASS);
        assert_eq!(air.clouds, Clouds::Ammonia);
        // Measured about 2.0e-3 methane, 2.3 g/mol, and a 27 km scale height
        assert!((1.5e-3..2.5e-3).contains(&air.fraction(Gas::Methane)));
        assert!((2.2..2.4).contains(&air.molar_mass()));
        assert!((20.0..30.0).contains(&air.scale_height_km(24.8)));
    }

    #[test]
    fn the_ice_giants_hold_far_more_methane_than_jupiter_under_methane_clouds() {
        let neptune = giant(47.0, 17.1);
        let jupiter = giant(112.0, JUPITER_MASS);
        assert_eq!(neptune.clouds, Clouds::Methane);
        assert!(neptune.fraction(Gas::Methane) > 10.0 * jupiter.fraction(Gas::Methane));
    }

    #[test]
    fn every_mix_adds_up_to_one() {
        for air in [
            rocky(255.0, 288.0, 1.0),
            rocky(206.0, 210.0, 0.006),
            rocky(300.0, 737.0, 92.0),
            rocky(83.0, 94.0, 1.5),
            giant(112.0, JUPITER_MASS),
            giant(47.0, 17.1),
            giant(1200.0, JUPITER_MASS),
        ] {
            assert!((air.mix.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn earth_air_holds_a_few_tenths_of_a_percent_of_water_vapour() {
        let air = rocky(255.0, 288.0, 1.013);
        // about 0.4% over the whole column, and up to 4% in humid air near the ground
        assert!((0.002..0.006).contains(&air.fraction(Gas::Water)));
    }

    #[test]
    fn air_too_cold_for_liquid_water_holds_almost_no_vapour() {
        assert!(rocky(200.0, 230.0, 1.0).fraction(Gas::Water) < 1e-4);
    }
}
