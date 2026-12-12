use hecs::{Entity, World};

use crate::sim::{
    geomes::{Geome, GeomeStack, Layer},
    sensor::Observations,
};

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

/// The largest difference between two probabilities that count as equal
const SAME: f64 = 1e-9;

/// Shows what the sensors know about one layer of one tile
#[derive(Debug, Clone, PartialEq)]
pub enum Knowledge {
    /// No sensor has read the tile
    Unmapped,
    /// The sensors read the tile but cannot see this layer
    Hidden,
    /// The geomes that still fit, as stripes whose widths add up to 1
    Stripes(Vec<Stripe>),
}

/// One strip of a tile, with no geome for the share of the geomes that get no stripe of their own
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stripe {
    pub geome: Option<Geome>,
    pub width: f64,
}

/// Holds what the sensors know about each layer of each tile of a body
pub struct KnownGeomes(pub Vec<[Knowledge; 3]>);

impl KnownGeomes {
    /// Make the knowledge of a body with `tiles` that no sensor has read
    pub fn unmapped(tiles: usize) -> Self {
        Self(vec![Layer::ALL.map(|_| Knowledge::Unmapped); tiles])
    }

    pub fn layer(&self, layer: Layer) -> impl Iterator<Item = &Knowledge> + '_ {
        let i = Layer::ALL
            .iter()
            .position(|l| *l == layer)
            .expect("Layer::ALL holds every layer");
        self.0.iter().map(move |layers| &layers[i])
    }
}

pub fn update_known_geomes(world: &World, body: Entity) {
    let observations = world
        .get::<&Observations>(body)
        .expect("every body has Observations");
    let mut known = world
        .get::<&mut KnownGeomes>(body)
        .expect("every body has KnownGeomes");
    // The prior is the same for every tile
    let prior = posterior(&Observations::default(), 0);
    for (tile, layers) in known.0.iter_mut().enumerate() {
        *layers = tile_knowledge(&observations, tile as u32, &prior);
    }
}

/// Get what the sensors know about each layer of tile `tile`, in order of `Layer::ALL`
pub fn tile_knowledge(
    observations: &Observations,
    tile: u32,
    prior: &[(GeomeStack, f64)],
) -> [Knowledge; 3] {
    let mapped = observations
        .0
        .values()
        .any(|tiles| tiles[tile as usize].weight > 0.0);
    if !mapped {
        return Layer::ALL.map(|_| Knowledge::Unmapped);
    }

    let stacks = posterior(observations, tile);
    // readings that leave a layer at its prior say nothing about that layer
    Layer::ALL.map(|layer| {
        let geomes = marginal(&stacks, layer);
        if is_same(&geomes, &marginal(&prior, layer)) {
            Knowledge::Hidden
        } else {
            Knowledge::Stripes(stripes(geomes))
        }
    })
}

/// Get the probability of each geome of `layer`, from the probability of each stack
fn marginal(stacks: &[(GeomeStack, f64)], layer: Layer) -> Vec<(Geome, f64)> {
    let mut out: Vec<(Geome, f64)> = vec![];
    for (stack, p) in stacks {
        let geome = layer.geome(stack);
        match out.iter_mut().find(|(g, _)| *g == geome) {
            Some((_, total)) => *total += p,
            None => out.push((geome, *p)),
        }
    }
    out
}

fn stripes(mut geomes: Vec<(Geome, f64)>) -> Vec<Stripe> {
    // the smallest share that gets its own stripe
    const FLOOR: f64 = 0.05;
    // the most geomes that one tile could name
    const MOST: usize = 3;

    geomes.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut named = geomes
        .iter()
        .take(MOST)
        .take_while(|(_, p)| *p >= FLOOR)
        .count();

    // A geome that ties with a geome that gets no stripe also gets no stripe
    while named > 0
        && geomes
            .get(named)
            .is_some_and(|next| geomes[named - 1].1 - next.1 < SAME)
    {
        named -= 1;
    }

    let shown: f64 = geomes[..named].iter().map(|(_, p)| p).sum();
    let other = 1.0 - shown;
    let mut out: Vec<Stripe> = geomes[..named]
        .iter()
        .map(|&(geome, p)| Stripe {
            geome: Some(geome),
            // The named stripes fill the tile when the other geomes have too small a share
            width: if other < FLOOR { p / shown } else { p },
        })
        .collect();
    if other >= FLOOR {
        out.push(Stripe {
            geome: None,
            width: other,
        });
    }
    out
}

/// true if two lists give each geome the same probability
fn is_same(a: &[(Geome, f64)], b: &[(Geome, f64)]) -> bool {
    a.iter().all(|(geome, p)| {
        b.iter()
            .any(|(other, q)| other == geome && (p - q).abs() < SAME)
    })
}

/// How much of a body each kind of paint covers, as a part of the whole body
pub struct Composition {
    /// Each geome of the layer, with the part where it is only stripe and the part of its stripes on shared tiles
    pub geomes: Vec<(Geome, f64, f64)>,
    pub other: f64,
    pub hidden: f64,
    pub unmapped: f64,
}

pub fn composition(known: &KnownGeomes, layer: Layer) -> Composition {
    let share = 1.0 / known.0.len().max(1) as f64;
    let mut out = Composition {
        geomes: layer.geomes().into_iter().map(|g| (g, 0.0, 0.0)).collect(),
        other: 0.0,
        hidden: 0.0,
        unmapped: 0.0,
    };

    // hey yeah a frickin' BIRD called and it wants its nest back
    for tile in known.layer(layer) {
        match tile {
            Knowledge::Unmapped => out.unmapped += share,
            Knowledge::Hidden => out.hidden += share,
            Knowledge::Stripes(stripes) => {
                let alone = stripes.len() == 1;
                for stripe in stripes {
                    let Some(geome) = stripe.geome else {
                        out.other += stripe.width * share;
                        continue;
                    };
                    let (_, solid, shared) = out
                        .geomes
                        .iter_mut()
                        .find(|(g, _, _)| *g == geome)
                        .expect("stripes only name geomes of their own layer");
                    if alone {
                        *solid += share;
                    } else {
                        *shared += stripe.width * share;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::sim::{
        geomes::{CrustGeome, MantleGeome, SurfaceGeome},
        sensor::{Instrument, TileObservation},
    };

    /// Get what the sensors know about each layer of the only tile of `observations`
    fn known(observations: &Observations) -> [Knowledge; 3] {
        tile_knowledge(observations, 0, &posterior(&Observations::default(), 0))
    }

    /// Get the total probability of the stacks that `pick` selects
    fn share(stacks: &[(GeomeStack, f64)], pick: impl Fn(&GeomeStack) -> bool) -> f64 {
        stacks
            .iter()
            .filter(|(stack, _)| pick(stack))
            .map(|(_, p)| p)
            .sum()
    }

    /// Make the observations of one tile that reads exactly like fresh mare, with `weight`
    fn fresh_mare(weight: f64) -> Observations {
        reads_like(
            GeomeStack {
                surface: Some(SurfaceGeome::ImpactEjecta),
                crust: CrustGeome::Mafic,
                mantle: MantleGeome::Rock,
            },
            weight,
        )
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

    /// Makes the observations of one tile that reads exactly like `stack`, with `weight`
    fn reads_like(stack: GeomeStack, weight: f64) -> Observations {
        let mean = Instrument::IrSpectrometer
            .signature(&stack)
            .iter()
            .map(|band| band.mean)
            .collect();
        let tile = TileObservation { mean, weight };
        Observations(HashMap::from([(Instrument::IrSpectrometer, vec![tile])]))
    }

    fn stripes_of(knowledge: &Knowledge) -> &[Stripe] {
        match knowledge {
            Knowledge::Stripes(stripes) => stripes,
            other => panic!("expected stripes, got {other:?}"),
        }
    }

    #[test]
    fn a_tile_with_no_readings_is_unmapped_in_every_layer() {
        let knowledge = tile_knowledge(
            &Observations::default(),
            0,
            &posterior(&Observations::default(), 0),
        );
        assert!(knowledge.iter().all(|k| *k == Knowledge::Unmapped));
    }

    #[test]
    fn one_pass_over_fresh_mare_gives_a_wide_mafic_stripe_and_a_thin_basaltic_one() {
        let [_, crust, _] =
            tile_knowledge(&fresh_mare(1.0), 0, &posterior(&Observations::default(), 0));
        let stripes = stripes_of(&crust);
        assert_eq!(stripes.len(), 2);
        assert_eq!(stripes[0].geome, Some(Geome::Crust(CrustGeome::Mafic)));
        assert_eq!(stripes[1].geome, Some(Geome::Crust(CrustGeome::Basaltic)));
        assert!(stripes[0].width > stripes[1].width);
        assert!((stripes[0].width + stripes[1].width - 1.0).abs() < 1e-9);
    }

    #[test]
    fn enough_passes_over_fresh_mare_make_its_crust_solid_mafic() {
        let [_, crust, _] = tile_knowledge(
            &fresh_mare(100.0),
            0,
            &posterior(&Observations::default(), 0),
        );
        assert_eq!(
            stripes_of(&crust),
            [Stripe {
                geome: Some(Geome::Crust(CrustGeome::Mafic)),
                width: 1.0,
            }]
        );
    }

    #[test]
    fn bare_crust_and_fresh_ejecta_look_alike_so_each_gets_half_the_surface() {
        let [surface, _, _] = tile_knowledge(
            &fresh_mare(10.0),
            0,
            &posterior(&Observations::default(), 0),
        );
        let stripes = stripes_of(&surface);
        assert_eq!(stripes.len(), 2);
        assert!(stripes
            .iter()
            .all(|stripe| (stripe.width - 0.5).abs() < 1e-9));
    }

    #[test]
    fn the_mantle_is_hidden_from_the_ir_spectrometer() {
        let [_, _, mantle] = tile_knowledge(
            &fresh_mare(10.0),
            0,
            &posterior(&Observations::default(), 0),
        );
        assert_eq!(mantle, Knowledge::Hidden);
    }

    #[test]
    fn frost_names_an_ice_crust_and_leaves_the_rest_unnamed() {
        let frost = GeomeStack {
            surface: Some(SurfaceGeome::WaterIce),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let [_, crust, _] = tile_knowledge(
            &reads_like(frost, 10.0),
            0,
            &posterior(&Observations::default(), 0),
        );
        let stripes = stripes_of(&crust);
        assert_eq!(stripes.len(), 2);
        assert_eq!(stripes[0].geome, Some(Geome::Crust(CrustGeome::Ice)));
        assert_eq!(stripes[1].geome, None);
    }

    #[test]
    fn updating_a_body_brings_its_known_geomes_up_to_date() {
        let mut world = World::new();
        let body = world.spawn((fresh_mare(10.0), KnownGeomes::unmapped(1)));
        update_known_geomes(&world, body);
        let known = world.get::<&KnownGeomes>(body).unwrap();
        assert!(matches!(known.0[0][1], Knowledge::Stripes(_)));
        assert_eq!(known.0[0][2], Knowledge::Hidden);
    }

    #[test]
    fn a_layer_of_known_geomes_is_that_slot_of_every_tile() {
        let known = KnownGeomes(vec![
            [Knowledge::Unmapped, Knowledge::Hidden, Knowledge::Unmapped],
            [Knowledge::Hidden, Knowledge::Unmapped, Knowledge::Unmapped],
        ]);
        let crust: Vec<&Knowledge> = known.layer(Layer::Crust).collect();
        assert_eq!(crust, [&Knowledge::Hidden, &Knowledge::Unmapped]);
    }
}
