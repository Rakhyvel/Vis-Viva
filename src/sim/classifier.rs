use crate::sim::{geomes::GeomeStack, sensor::Observations};

/// Gives the probability of each geome stack on a tile, from the sensor readings of that tile
pub fn posterior(observations: &Observations, tile: u32) -> Vec<(GeomeStack, f64)> {
    let stacks = GeomeStack::all();
    let logs: Vec<f64> = stacks
        .iter()
        .map(|stack| log_likelihood(observations, tile, stack))
        .collect();

    // shift by the best score to prevent exp underflow
    let best = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<f64> = logs.iter().map(|log| (log - best).exp()).collect();
    let total: f64 = weights.iter().sum();
    stacks
        .into_iter()
        .zip(weights)
        .map(|(stack, weight)| (stack, weight / total))
        .collect()
}

/// Gives the log of the probability of the readings on a tile, if the tile has `stack`
fn log_likelihood(observations: &Observations, tile: u32, stack: &GeomeStack) -> f64 {
    observations
        .0
        .iter()
        .map(|(instrument, tiles)| {
            let seen = &tiles[tile as usize];
            let noise = instrument.noise().powi(2) / seen.weight;
            instrument
                .signature(stack)
                .iter()
                .zip(&seen.mean)
                .map(|(band, z)| {
                    let variance = band.sigma.powi(2) + noise;
                    -0.5 * ((z - band.mean).powi(2) / variance + variance.ln())
                })
                .sum::<f64>()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::sim::{
        geomes::{CrustGeome, MantleGeome, SurfaceGeome},
        sensor::{Instrument, TileObservation},
    };

    /// Gives the total probability of the stacks that `pick` selects
    fn share(stacks: &[(GeomeStack, f64)], pick: impl Fn(&GeomeStack) -> bool) -> f64 {
        stacks
            .iter()
            .filter(|(stack, _)| pick(stack))
            .map(|(_, p)| p)
            .sum()
    }

    /// Makes the observations of one tile that reads exactly like fresh mare, with `weight`
    fn fresh_mare(weight: f64) -> Observations {
        let stack = GeomeStack {
            surface: Some(SurfaceGeome::ImpactEjecta),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let mean = Instrument::IrSpectrometer
            .signature(&stack)
            .iter()
            .map(|band| band.mean)
            .collect();
        let tile = TileObservation { mean, weight };
        Observations(HashMap::from([(Instrument::IrSpectrometer, vec![tile])]))
    }

    #[test]
    fn a_tile_with_no_readings_could_be_any_stack() {
        let stacks = posterior(&Observations::default(), 0);
        let even = 1.0 / stacks.len() as f64;
        assert!(stacks.iter().all(|(_, p)| (p - even).abs() < 1e-12));
    }

    #[test]
    fn one_pass_over_fresh_mare_rules_out_ice_and_dust() {
        let stacks = posterior(&fresh_mare(1.0), 0);
        let ice = share(&stacks, |stack| stack.crust == CrustGeome::Ice);
        let dust = share(&stacks, |stack| {
            stack.surface == Some(SurfaceGeome::Regolith)
        });
        assert!(ice < 0.01);
        assert!(dust < 0.01);
    }

    #[test]
    fn more_passes_separate_mafic_from_basaltic_crust() {
        let mafic = |weight| {
            share(&posterior(&fresh_mare(weight), 0), |stack| {
                stack.crust == CrustGeome::Mafic
            })
        };
        assert!(mafic(1.0) < 0.95);
        assert!(mafic(100.0) > 0.99);
    }

    #[test]
    fn the_ir_spectrometer_says_nothing_about_the_mantle() {
        let stacks = posterior(&fresh_mare(10.0), 0);
        let ocean = share(&stacks, |stack| stack.mantle == MantleGeome::Ocean);
        assert!((ocean - 1.0 / 3.0).abs() < 1e-9);
    }
}
