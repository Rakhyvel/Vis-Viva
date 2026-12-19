use crate::sim::atmosphere::{Atmosphere, Clouds, Gas, Haze};

/// RGB of the light that a molecule of Earth's air scatters, in m^2 (Bucholtz 1995)
const AIR_RAYLEIGH: [f64; 3] = [2.37e-31, 4.58e-31, 1.11e-30];
// TODO: A bit methane-specific, maybe an absoption(gas: Gas) -> Spectra?
/// RGB of the light that a molecule of methane soaks up, in m^2 (Karkoschka 1994)
const METHANE_ABSORPTION: [f64; 3] = [2.2e-30, 5.6e-31, 0.0];
const AVOGADRO: f64 = 6.022e23;
const PASCALS_PER_BAR: f64 = 1e5;

/// How the air of a body scatters and soaks up light in RGB
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Optics {
    pub rayleigh: [f64; 3],
    pub absorption: [f64; 3],
    pub scale_height: f64,
    pub haze: Option<Aerosol>,
    pub clouds: Option<CloudTops>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aerosol {
    /// How much a beam of the haze takes out per m
    pub extinction: [f64; 3],
    pub albedo: [f64; 3],
    pub asymmetry: [f64; 3],
    pub scale_height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudTops {
    pub albedo: [f64; 3],
    pub cover: f64,
    pub contrast: [f64; 3],
}

impl Optics {
    pub fn of(air: &Atmosphere, gravity: f64) -> Self {
        let scale_height = air.scale_height_km(gravity) * 1000.0;
        let column_mass = air.pressure * PASCALS_PER_BAR / gravity;
        let molecules = column(air, gravity);

        let bottom = molecules / scale_height;
        let strength: f64 = Gas::ALL
            .iter()
            .map(|&gas| air.fraction(gas) * scattering(gas))
            .sum();
        let methane = air.fraction(Gas::Methane);
        Optics {
            rayleigh: AIR_RAYLEIGH.map(|sigma| bottom * strength * sigma),
            absorption: METHANE_ABSORPTION.map(|sigma| bottom * methane * sigma),
            scale_height,
            haze: aerosol(air.haze, column_mass, scale_height),
            clouds: cloud_tops(air),
        }
    }

    pub fn reflectance(&self, floor: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|c| {
            let gas_scattered = self.rayleigh[c] * self.scale_height;
            let gas_absorbed = self.absorption[c] * self.scale_height;
            let (haze_scattered, haze_absorbed, haze_g) =
                self.haze.map_or((0.0, 0.0, 0.0), |haze| {
                    let depth = haze.extinction[c] * haze.scale_height;
                    (
                        depth * haze.albedo[c],
                        depth * (1.0 - haze.albedo[c]),
                        haze.asymmetry[c],
                    )
                });
            let scattered = gas_scattered + haze_scattered;
            let depth = scattered + gas_absorbed + haze_absorbed;
            if depth == 0.0 {
                return floor[c];
            }

            let asymetry = if scattered > 0.0 {
                // haze is asymmetrical
                haze_scattered * haze_g / scattered
            } else {
                // gas scatters symetrically
                0.0
            };
            slab(depth, scattered / depth, asymetry, floor[c])
        })
    }

    /// Get the color of the ground, mixed with the color of the clouds, if any
    pub fn floor_under(&self, ground: [f64; 3]) -> [f64; 3] {
        self.clouds.map_or(ground, |tops| {
            std::array::from_fn(|c| ground[c] + (tops.albedo[c] - ground[c]) * tops.cover)
        })
    }
}

/// how much `gas` scatters, as a share of what a moleculre of Earth's air scatters
fn scattering(gas: Gas) -> f64 {
    // from the refractive index of each gas, and measured for CO2 (Sneep and Ubachs 2005)
    // TODO: A bit simplistic, might want to do the independent wavelengths
    match gas {
        Gas::Hydrogen => 0.21,
        Gas::Helium => 0.014,
        Gas::Methane => 2.2,
        Gas::Nitrogen => 1.0,
        Gas::CarbonDioxide => 2.4,
        Gas::Water => 0.75,
    }
}

fn aerosol(haze: Haze, column_mass: f64, gas_scale_height: f64) -> Option<Aerosol> {
    // the air over each m^2 of Titan's ground [kg]
    const TITAN_COLUMN_MASS: f64 = 1.467e5 / 1.352;
    // titans smog straight down, how much light it scatters, and how far forward (Tomasko et al 2008)
    const TITAN_DEPTH: [f64; 3] = [6.1, 8.1, 12.1];
    const TITAN_ALBEDO: [f64; 3] = [0.95, 0.90, 0.78];
    const TITAN_ASYMMETRY: [f64; 3] = [0.64, 0.65, 0.66];

    let (depth, albedo, asymmetry, height) = match haze {
        Haze::None => return None,
        // Mars between dust storms (Lemmon et al. 2015, Wolff et al. 2009, Tomasko et al. 1999)
        Haze::Dust => ([0.5; 3], [0.97, 0.92, 0.84], [0.69, 0.72, 0.76], 1.0),
        // thicker air holds up more smog for longer
        Haze::Tholin => {
            let share = column_mass / TITAN_COLUMN_MASS;
            (
                TITAN_DEPTH.map(|d| d * share),
                TITAN_ALBEDO,
                TITAN_ASYMMETRY,
                5.0,
            )
        }
        // smog made from metal-rich air in the lab forms as fast as Titan's and has its colour (He et al. 2018)
        Haze::Hydrocarbon => (TITAN_DEPTH, TITAN_ALBEDO, TITAN_ASYMMETRY, 5.0),
    };
    let scale_height = height * gas_scale_height;
    Some(Aerosol {
        extinction: depth.map(|d| d / scale_height),
        albedo,
        asymmetry,
        scale_height,
    })
}

fn cloud_tops(air: &Atmosphere) -> Option<CloudTops> {
    if air.cover == 0.0 {
        return None;
    }
    let (albedo, contrast) = match air.clouds {
        // deep air that sends no light back, on a giant with no clouds
        Clouds::None => ([0.0; 3], [0.0; 3]),
        // fresh ice and droplets are white, and warm giants band them a little
        Clouds::Water => ([0.8; 3], [0.08; 3]),
        // the ice giants are nearly featureless
        Clouds::Methane => ([0.8; 3], [0.03; 3]),
        // Jupiter's zones and belts on average (Mallama et al. 2017), with brown belts that soak up blue the most
        Clouds::Ammonia => ([0.82, 0.81, 0.66], [0.12, 0.15, 0.25]),
        // Venus, which an unknown absorber in its clouds yellows, shows no bands to the eye (Mallama et al. 2017)
        Clouds::SulfuricAcid => ([0.94, 0.95, 0.91], [0.0; 3]),
        // Kepler-7b, the one hot giant whose clouds were seen (Demory et al. 2013)
        Clouds::Silicate => ([0.53; 3], [0.05; 3]),
    };
    Some(CloudTops {
        albedo,
        cover: air.cover,
        contrast,
    })
}

/// How much of the light falling on a layer of `depth` comes back up (Toon et al. 1989)
fn slab(depth: f64, albedo: f64, asymmetry: f64, floor: f64) -> f64 {
    let g1 = 2.0 - albedo * (1.0 + asymmetry);
    let g2 = albedo * (1.0 - asymmetry);
    let k = (g1 * g1 - g2 * g2).max(0.0).sqrt();
    // past this the layer is basically endless, and cosh would overflow anyways
    let kt = (k * depth).min(50.0);

    let sinh_over_k = if k > 1e-9 { kt.sinh() / k } else { depth };
    let below = kt.cosh() + g1 * sinh_over_k;
    let reflected = g2 * sinh_over_k / below;
    let through = 1.0 / below;
    reflected + through * through * floor / (1.0 - reflected * floor)
}

fn column(air: &Atmosphere, gravity: f64) -> f64 {
    let column_mass = air.pressure * PASCALS_PER_BAR / gravity;
    column_mass / (air.molar_mass() / 1000.0 / AVOGADRO)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirColumn {
    pub infrared: Infrared,
    /// how much air sits on each cm^2 of ground, in grams
    pub mass_g_cm2: f64,
}

impl AirColumn {
    pub const CLEAR: AirColumn = AirColumn {
        infrared: Infrared::CLEAR,
        mass_g_cm2: 0.0,
    };

    pub fn of(air: &Atmosphere, gravity: f64) -> Self {
        // the weight of the air on each m^2 is its pressure, which gives kg/m^2, and 10 kg/m^2 is 1 g/cm^2
        let kg_m2 = air.pressure * PASCALS_PER_BAR / gravity;
        AirColumn {
            infrared: Infrared::of(air, gravity),
            mass_g_cm2: kg_m2 / 10.0,
        }
    }
}

/// What air does to IR readings, in its bands of `BANDS_UM`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Infrared {
    /// how much gas soaks up straight down through all the air, as an optical depth
    pub gas: [f64; 3],
    /// how much haze hides the ground straight down, as an optical depth - forward scatter
    pub haze: [f64; 3],
}

impl Infrared {
    pub const CLEAR: Infrared = Infrared {
        gas: [0.0; 3],
        haze: [0.0; 3],
    };

    pub fn of(air: &Atmosphere, gravity: f64) -> Self {
        const IR_HAZE_ALBEDO: f64 = 0.95;

        let optics = Optics::of(air, gravity);
        let molecules = column(air, gravity);
        let gas = std::array::from_fn(|band| {
            Gas::ALL
                .iter()
                .map(|&gas| molecules * air.fraction(gas) * ir_absorption(gas)[band])
                .sum()
        });
        let haze = if optics.clouds.is_some_and(|tops| tops.cover == 1.0) {
            // too many clouds, can't see the ground at all
            [f64::INFINITY; 3]
        } else {
            optics.haze.map_or([0.0; 3], |aerosol| {
                let green = aerosol.extinction[1] * aerosol.scale_height;
                // light that the haze scatters forward still carries the bands of the ground (van de Hulst 1980)
                let hiding = 1.0 - IR_HAZE_ALBEDO * aerosol.asymmetry[0]; // red's closest to IR
                ir_haze(air.haze).map(|share| green * share * hiding)
            })
        };
        Infrared { gas, haze }
    }

    /// the amount of light that makes it through the air and ground reflection
    pub fn through(&self, depths: &[f64], airmass: f64) -> Vec<f64> {
        depths
            .iter()
            .zip(self.gas)
            .zip(self.haze)
            .map(|((depth, gas), haze)| {
                // how much light came from the ground
                let ground = (-haze * airmass).exp();
                // roundtrip how much light the gas soaks up
                let kept = (-gas * airmass).exp();
                ground * (1.0 - (1.0 - depth) * kept)
            })
            .collect()
    }
}

fn ir_absorption(gas: Gas) -> [f64; 3] {
    match gas {
        Gas::CarbonDioxide => [0.0, 9.0e-29, 2.1e-28], // from OMEGA and CRISM
        Gas::Water => [7.2e-29, 7.0e-28, 1.3e-27],
        Gas::Methane => [2.9e-30, 6.7e-30, 9.6e-30], // from Cassini VIMS

        Gas::Hydrogen | Gas::Helium | Gas::Nitrogen => [0.0; 3], // no bands at these wavelengths
    }
}

/// how thicc the haze is in each band of IR
fn ir_haze(haze: Haze) -> [f64; 3] {
    match haze {
        Haze::None => [0.0; 3],
        Haze::Dust => [1.0, 0.8, 0.6], // (Wolff et al. 2009)
        Haze::Tholin | Haze::Hydrocarbon => [0.36, 0.13, 0.074], // (Tomasko et al. 2008)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::atmosphere::{giant, rocky};

    /// Gets the optical depth straight down through all of the air
    fn depth(per_m: [f64; 3], scale_height: f64) -> [f64; 3] {
        per_m.map(|b| b * scale_height)
    }

    #[test]
    fn earth_air_scatters_a_tenth_of_green_light_and_far_more_blue_than_red() {
        let optics = Optics::of(&rocky(255.0, 288.0, 1.013), 9.81);
        let [red, green, blue] = depth(optics.rayleigh, optics.scale_height);
        // Measured 0.097 at 550 nm (Bucholtz 1995)
        assert!((0.09..0.11).contains(&green));
        assert!(blue > 4.0 * red);
    }

    #[test]
    fn titan_air_is_about_one_optical_depth_under_smog_that_hides_the_ground() {
        let optics = Optics::of(&rocky(83.0, 94.0, 1.47), 1.35);
        // About 1.1 from the PDS formula that Bazzon et al. 2014 use
        assert!((0.9..1.3).contains(&depth(optics.rayleigh, optics.scale_height)[1]));
        let haze = optics.haze.expect("Titan has smog");
        let [red, green, blue] = depth(haze.extinction, haze.scale_height);
        // Measured about 8 at 550 nm by Huygens (Tomasko et al. 2008)
        assert!((7.0..9.0).contains(&green));
        assert!(blue > green && green > red);
        assert!(haze.albedo[2] < haze.albedo[0]);
    }

    #[test]
    fn mars_dust_outweighs_its_thin_air_and_soaks_up_blue() {
        let optics = Optics::of(&rocky(206.0, 210.0, 0.006), 3.72);
        let gas = depth(optics.rayleigh, optics.scale_height)[1];
        let haze = optics.haze.expect("Mars has dust");
        assert!(depth(haze.extinction, haze.scale_height)[1] > 100.0 * gas);
        assert!(haze.albedo[2] < haze.albedo[0]);
    }

    #[test]
    fn neptune_methane_soaks_up_red_while_its_hydrogen_scatters_blue() {
        let optics = Optics::of(&giant(47.0, 17.1), 11.15);
        let [red_absorbed, _, blue_absorbed] = depth(optics.absorption, optics.scale_height);
        let [red_scattered, _, blue_scattered] = depth(optics.rayleigh, optics.scale_height);
        assert!(red_absorbed > red_scattered);
        assert_eq!(blue_absorbed, 0.0);
        assert!(blue_scattered > 4.0 * red_scattered);
    }

    #[test]
    fn jupiter_holds_too_little_methane_to_color_it() {
        let optics = Optics::of(&giant(112.0, 317.8), 24.8);
        assert!(depth(optics.absorption, optics.scale_height)[0] < 0.01);
    }

    #[test]
    fn venus_clouds_hide_the_ground_under_little_air() {
        let optics = Optics::of(&rocky(300.0, 737.0, 92.0), 8.87);
        assert_eq!(optics.clouds.expect("Venus is under cloud").cover, 1.0);
        assert!(depth(optics.rayleigh, optics.scale_height)[1] < 0.02);
    }

    #[test]
    fn the_ground_shows_through_clear_air_but_a_giant_has_none_to_show() {
        assert!(Optics::of(&rocky(206.0, 210.0, 0.006), 3.72)
            .clouds
            .is_none());
        let earth = Optics::of(&rocky(255.0, 288.0, 1.013), 9.81);
        assert!(earth.clouds.expect("Earth has clouds").cover < 1.0);
        let clear = Optics::of(&giant(600.0, 317.8), 24.8);
        let floor = clear.clouds.expect("a giant has no ground");
        assert_eq!((floor.cover, floor.albedo), (1.0, [0.0; 3]));
    }

    #[test]
    fn clear_air_leaves_the_readings_as_they_are() {
        let depths = [0.15, 0.0, 0.02];
        let read = Infrared::CLEAR.through(&depths, 2.0);
        assert!(read.iter().zip(depths).all(|(a, b)| (a - b).abs() < 1e-12));
    }

    #[test]
    fn mars_air_makes_mafic_crust_read_a_deeper_3_micrometer_band_than_bare_silicate() {
        let air = Infrared::of(&rocky(206.0, 210.0, 0.006), 3.72);
        let mafic = air.through(&[0.15, 0.0, 0.02], 2.0);
        // bare fresh silicate shows 0.3 at 3 micrometers
        assert!(mafic[2] > 0.3);
        // and the dust makes the iron band shallower
        assert!(mafic[0] < 0.15);
    }

    #[test]
    fn earth_air_hides_the_grounds_3_micrometer_band() {
        let air = Infrared::of(&rocky(255.0, 288.0, 1.013), 9.81);
        let bare = air.through(&[0.0; 3], 2.0)[2];
        let ice = air.through(&[0.0, 0.5, 0.9], 2.0)[2];
        assert!((ice - bare).abs() < 0.02);
    }

    #[test]
    fn titan_smog_leaves_only_a_faint_trace_of_the_ground_in_its_window_at_2_micrometers() {
        let air = Infrared::of(&rocky(83.0, 94.0, 1.47), 1.35);
        let ice = air.through(&[0.0, 0.5, 0.9], 2.0)[1];
        let rock = air.through(&[0.15, 0.0, 0.02], 2.0)[1];
        assert!(ice > rock && ice - rock < 0.05);
    }

    #[test]
    fn a_longer_path_through_the_air_reads_deeper_gas_bands() {
        let air = Infrared::of(&rocky(255.0, 288.0, 1.013), 9.81);
        assert!(air.through(&[0.0; 3], 6.0)[1] > air.through(&[0.0; 3], 2.0)[1]);
    }

    #[test]
    fn haze_that_sends_a_colour_further_forward_sends_less_of_it_back() {
        let optics = Optics {
            rayleigh: [0.0; 3],
            absorption: [0.0; 3],
            scale_height: 1.0,
            haze: Some(Aerosol {
                extinction: [1.0; 3],
                albedo: [0.9; 3],
                asymmetry: [0.3, 0.6, 0.9],
                scale_height: 1.0,
            }),
            clouds: None,
        };
        let [red, green, blue] = optics.reflectance([0.0; 3]);
        assert!(red > green && green > blue);
    }

    #[test]
    fn mars_dust_sends_blue_further_forward_than_red() {
        let haze = Optics::of(&rocky(206.0, 210.0, 0.006), 3.72)
            .haze
            .expect("Mars has dust");
        assert!(haze.asymmetry[2] > haze.asymmetry[0]);
    }

    #[test]
    fn earth_has_about_a_thousand_grams_of_air_on_each_square_cm_and_mars_sixteen() {
        let earth = AirColumn::of(&rocky(255.0, 288.0, 1.013), 9.81);
        let mars = AirColumn::of(&rocky(206.0, 210.0, 0.006), 3.72);
        assert!((1000.0..1070.0).contains(&earth.mass_g_cm2));
        assert!((15.0..17.0).contains(&mars.mass_g_cm2));
    }
}
