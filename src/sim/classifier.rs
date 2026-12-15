use hecs::{Entity, World};

use crate::sim::{
    atmosphere::{rocky, Atmosphere, THINNEST_BAR},
    bodies::{greenhouse_factor, Body, GASEOUS_BAR},
    geomes::{Geome, GeomeStack, Layer},
    optics::Infrared,
    sensor::{Band, Instrument, Observations},
};

/// any chance below this adds too much to a tile to be worked out
const NEGLIGIBLE: f64 = 1e-6;

/// What kind of atmosphere a body might have
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirGuess {
    pub pressure: f64,
    pub temperature: f64,
    pub air: Option<Atmosphere>,
    pub infrared: Infrared,
}

/// What the sensors know about the atmosphere of a body
pub struct KnownAtmosphere {
    pub guesses: Vec<(AirGuess, f64)>,
    /// has a sensor even read the atmo for this body yet?
    pub read: bool,
}

impl KnownAtmosphere {
    pub fn unknown(body: &Body) -> Self {
        let guesses = air_guesses(body.equilibrium_temperature(), body.surface_gravity());
        let even = 1.0 / guesses.len() as f64;
        Self {
            guesses: guesses.into_iter().map(|guess| (guess, even)).collect(),
            read: false,
        }
    }

    /// get the least likely and most likely air guesses
    pub fn likely_range(&self) -> (AirGuess, AirGuess) {
        const TAIL: f64 = 0.05;
        let mut below = 0.0;
        let mut low = None;
        let mut high = self.guesses[0].0;
        for (guess, chance) in &self.guesses {
            // keep resetting to the highest guess, just below 1-TAIL
            if below < 1.0 - TAIL {
                high = *guess;
            }
            below += chance;

            // latch the lowest guess when above TAIL
            if low.is_none() && below > TAIL {
                low = Some(*guess)
            }
        }
        (low.expect("the chances add up to one"), high)
    }

    pub fn likeliest(&self) -> AirGuess {
        self.guesses
            .iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .expect("gotta be at least one guess")
            .0
    }
}

/// Get every possible guess the sensors could give for a body
fn air_guesses(t_eq: f64, gravity: f64) -> Vec<AirGuess> {
    const STEPS: usize = 16;
    let none = AirGuess {
        pressure: 0.0,
        temperature: t_eq,
        air: None,
        infrared: Infrared::CLEAR,
    };
    std::iter::once(none)
        .chain((0..=STEPS).map(|i| {
            let pressure =
                THINNEST_BAR * (GASEOUS_BAR / THINNEST_BAR).powf(i as f64 / STEPS as f64);
            let temperature = t_eq * greenhouse_factor(pressure);
            let air = rocky(t_eq, temperature, pressure);
            AirGuess {
                pressure,
                temperature,
                air: Some(air),
                infrared: Infrared::of(&air, gravity),
            }
        }))
        .collect()
}

/// A possible config a tile could have
struct Stacks {
    all: Vec<GeomeStack>,
    bands: Vec<(Instrument, Vec<Vec<Band>>)>,
    /// indices into `bands` for unique bands
    kinds: Vec<usize>,
    /// how many bands the corresponding index in `kinds` holds
    counts: Vec<f64>,
}

impl Stacks {
    fn new(observations: &Observations) -> Self {
        let all = GeomeStack::all();
        // what would the instruments read from all the possible geomes
        let bands: Vec<(Instrument, Vec<Vec<Band>>)> = observations
            .0
            .keys()
            .map(|&instrument| {
                let bands = all
                    .iter()
                    .map(|stack| instrument.signature(stack))
                    .collect();
                (instrument, bands)
            })
            .collect();
        let mut kinds: Vec<usize> = vec![];
        let mut counts: Vec<f64> = vec![];
        for s in 0..all.len() {
            let same = |k: &usize| bands.iter().all(|(_, b)| b[*k] == b[s]);
            match kinds.iter().position(same) {
                // oh yeah ive seen this band its at i
                Some(i) => counts[i] += 1.0,

                // never seen this band in my life
                None => {
                    kinds.push(s);
                    counts.push(1.0);
                }
            }
        }
        Self {
            all,
            bands,
            kinds,
            counts,
        }
    }
}

/// Gives the probability of each geome stack on a tile, from the sensor readings of that tile
pub fn posterior(
    observations: &Observations,
    tile: u32,
    airs: &[(AirGuess, f64)],
) -> Vec<(GeomeStack, f64)> {
    stack_chances(observations, tile, &Stacks::new(observations), airs)
}

/// Gives the log of the probability of the readings of `tile`
fn log_likelihood(
    observations: &Observations,
    tile: u32,
    stacks: &Stacks,
    picks: &[usize],
    air: &Infrared,
) -> Vec<f64> {
    let mut logs = vec![0.0; picks.len()];
    for (instrument, bands) in &stacks.bands {
        let seen = &observations.0[instrument][tile as usize];
        if seen.weight == 0.0 {
            continue;
        }
        let noise = instrument.noise().powi(2) / seen.weight;
        // ground only
        let a = air.through(&vec![0.0; seen.mean.len()], seen.airmass);
        // how much light the air absorbs, not including the ground
        let b: Vec<f64> = air
            .through(&vec![1.0; seen.mean.len()], seen.airmass)
            .iter()
            .zip(&a)
            .map(|(top, a)| top - a)
            .collect();
        for (log, &s) in logs.iter_mut().zip(picks) {
            for (i, (band, z)) in bands[s].iter().zip(&seen.mean).enumerate() {
                // predict the observed spectrum
                let mean = a[i] + b[i] * band.mean;
                // the noise we'd get from the surface and just from the sensor
                let variance = (b[i] * band.sigma).powi(2) + noise;
                *log -= 0.5 * ((z - mean).powi(2) / variance + variance.ln());
            }
        }
    }
    logs
}

/// Convert log likelihoods into probabilities
fn normalized(logs: &[f64]) -> Vec<f64> {
    // shift by the best score to prevent exp underflow
    let best = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<f64> = logs.iter().map(|log| (log - best).exp()).collect();
    let total: f64 = weights.iter().sum();
    weights.into_iter().map(|weight| weight / total).collect()
}

fn log_mean_exp(logs: &[f64], counts: &[f64]) -> f64 {
    let best = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let sum: f64 = logs
        .iter()
        .zip(counts)
        .map(|(log, n)| n * (log - best).exp())
        .sum();
    best + (sum / counts.iter().sum::<f64>()).ln()
}

/// get all the tiles that have good observations
fn seen_tiles(observations: &Observations) -> Vec<u32> {
    let count = observations.0.values().map(Vec::len).max().unwrap_or(0);
    (0..count as u32)
        .filter(|&tile| {
            observations
                .0
                .values()
                .any(|tiles| tiles[tile as usize].weight > 0.0)
        })
        .collect()
}

fn update_air(observations: &Observations, known: &mut KnownAtmosphere) {
    let stacks = Stacks::new(observations);
    let seen = seen_tiles(observations);
    known.read = !seen.is_empty();
    let logs: Vec<f64> = known
        .guesses
        .iter()
        .map(|(guess, _)| {
            seen.iter()
                .map(|&tile| {
                    let fits =
                        log_likelihood(observations, tile, &stacks, &stacks.kinds, &guess.infrared);
                    log_mean_exp(&fits, &stacks.counts)
                })
                .sum()
        })
        .collect();
    for ((_, chance), p) in known.guesses.iter_mut().zip(normalized(&logs)) {
        *chance = p;
    }
}

fn stack_chances(
    observations: &Observations,
    tile: u32,
    stacks: &Stacks,
    airs: &[(AirGuess, f64)],
) -> Vec<(GeomeStack, f64)> {
    let picks: Vec<usize> = (0..stacks.all.len()).collect();
    let mut mixed = vec![0.0; picks.len()];
    for (guess, chance) in airs {
        if *chance < NEGLIGIBLE {
            continue; // not worth working out
        }
        let logs = log_likelihood(observations, tile, stacks, &picks, &guess.infrared);
        for (total, p) in mixed.iter_mut().zip(normalized(&logs)) {
            *total += chance * p;
        }
    }
    // removed negligible airs leave the rest a little short
    let total: f64 = mixed.iter().sum();
    stacks
        .all
        .iter()
        .copied()
        .zip(mixed.into_iter().map(|p| p / total))
        .collect()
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
    let mut air = world
        .get::<&mut KnownAtmosphere>(body)
        .expect("every body with tiles has a KnownAtmosphere");
    let mut known = world
        .get::<&mut KnownGeomes>(body)
        .expect("every body has KnownGeomes");
    // the air is the same per tile
    update_air(&observations, &mut air);
    // The prior is the same for every tile
    let prior = posterior(&Observations::default(), 0, &air.guesses);
    for (tile, layers) in known.0.iter_mut().enumerate() {
        *layers = tile_knowledge(&observations, tile as u32, &air.guesses, &prior);
    }
}

/// Get what the sensors know about each layer of tile `tile`, in order of `Layer::ALL`
pub fn tile_knowledge(
    observations: &Observations,
    tile: u32,
    airs: &[(AirGuess, f64)],
    prior: &[(GeomeStack, f64)],
) -> [Knowledge; 3] {
    knowledge(observations, tile, &Stacks::new(observations), airs, prior)
}

fn knowledge(
    observations: &Observations,
    tile: u32,
    stacks: &Stacks,
    airs: &[(AirGuess, f64)],
    prior: &[(GeomeStack, f64)],
) -> [Knowledge; 3] {
    let mapped = observations
        .0
        .values()
        .any(|tiles| tiles[tile as usize].weight > 0.0);
    if !mapped {
        return Layer::ALL.map(|_| Knowledge::Unmapped);
    }

    let stacks = stack_chances(observations, tile, stacks, airs);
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

    /// Gives the one air that clear readings need, no air at all
    fn clear() -> Vec<(AirGuess, f64)> {
        vec![(air_guesses(250.0, 9.81)[0], 1.0)]
    }

    #[test]
    fn a_tile_with_no_readings_could_be_any_stack() {
        let stacks = posterior(&Observations::default(), 0, &clear());
        let even = 1.0 / stacks.len() as f64;
        assert!(stacks.iter().all(|(_, p)| (p - even).abs() < 1e-12));
    }

    #[test]
    fn one_pass_over_fresh_mare_rules_out_ice_and_dust() {
        let stacks = posterior(&fresh_mare(1.0), 0, &clear());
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
            share(&posterior(&fresh_mare(weight), 0, &clear()), |stack| {
                stack.crust == CrustGeome::Mafic
            })
        };
        assert!(mafic(1.0) < 0.95);
        assert!(mafic(100.0) > 0.99);
    }

    #[test]
    fn the_ir_spectrometer_says_nothing_about_the_mantle() {
        let stacks = posterior(&fresh_mare(10.0), 0, &clear());
        let ocean = share(&stacks, |stack| stack.mantle == MantleGeome::Ocean);
        assert!((ocean - 1.0 / 3.0).abs() < 1e-9);
    }

    /// The weight of one pass over a lit tile, from the mean light on the day side
    const PASS: f64 = 0.25;

    /// Makes the observations of one tile that reads exactly like `stack`, after `passes` passes
    fn reads_like(stack: GeomeStack, passes: f64) -> Observations {
        let mean = Instrument::IrSpectrometer
            .signature(&stack)
            .iter()
            .map(|band| band.mean)
            .collect();
        let tile = TileObservation {
            mean,
            weight: passes * PASS,
            airmass: 2.0,
        };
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
            &clear(),
            &posterior(&Observations::default(), 0, &clear()),
        );
        assert!(knowledge.iter().all(|k| *k == Knowledge::Unmapped));
    }

    #[test]
    fn one_pass_over_fresh_mare_gives_a_wide_mafic_stripe_and_a_thin_basaltic_one() {
        let [_, crust, _] = tile_knowledge(
            &fresh_mare(1.0),
            0,
            &clear(),
            &posterior(&Observations::default(), 0, &clear()),
        );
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
            &clear(),
            &posterior(&Observations::default(), 0, &clear()),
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
            &clear(),
            &posterior(&Observations::default(), 0, &clear()),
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
            &clear(),
            &posterior(&Observations::default(), 0, &clear()),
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
            &clear(),
            &posterior(&Observations::default(), 0, &clear()),
        );
        let stripes = stripes_of(&crust);
        assert_eq!(stripes.len(), 2);
        assert_eq!(stripes[0].geome, Some(Geome::Crust(CrustGeome::Ice)));
        assert_eq!(stripes[1].geome, None);
    }

    #[test]
    fn updating_a_body_brings_its_known_geomes_up_to_date() {
        let mut world = World::new();
        let air = KnownAtmosphere {
            guesses: clear(),
            read: false,
        };
        let body = world.spawn((fresh_mare(10.0), KnownGeomes::unmapped(1), air));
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

    fn stack(surface: Option<SurfaceGeome>, crust: CrustGeome) -> GeomeStack {
        GeomeStack {
            surface,
            crust,
            mantle: MantleGeome::Rock,
        }
    }

    /// Makes the observations of tiles that each read exactly like their stack seen through `air`, at their own airmass
    fn read_through(air: &Infrared, tiles: &[(GeomeStack, f64)]) -> Observations {
        let tiles = tiles
            .iter()
            .map(|&(stack, airmass)| {
                let ground: Vec<f64> = Instrument::IrSpectrometer
                    .signature(&stack)
                    .iter()
                    .map(|band| band.mean)
                    .collect();
                TileObservation {
                    mean: air.through(&ground, airmass),
                    weight: 10.0 * PASS,
                    airmass,
                }
            })
            .collect();
        Observations(HashMap::from([(Instrument::IrSpectrometer, tiles)]))
    }

    /// Gets four kinds of ground, each read at four angles, with fresh mare straight down first
    fn varied_ground() -> Vec<(GeomeStack, f64)> {
        let kinds = [
            stack(Some(SurfaceGeome::ImpactEjecta), CrustGeome::Mafic),
            stack(Some(SurfaceGeome::Regolith), CrustGeome::Basaltic),
            stack(None, CrustGeome::Silicate),
            stack(Some(SurfaceGeome::Regolith), CrustGeome::Anorthositic),
        ];
        (0..16)
            .map(|i| (kinds[i % 4], [2.0, 3.0, 5.0, 8.0][i / 4]))
            .collect()
    }

    fn unknown(guesses: Vec<AirGuess>) -> KnownAtmosphere {
        let even = 1.0 / guesses.len() as f64;
        KnownAtmosphere {
            guesses: guesses.into_iter().map(|guess| (guess, even)).collect(),
            read: false,
        }
    }

    #[test]
    fn the_guesses_go_from_no_air_to_the_thickest_air_that_still_shows_tiles() {
        let guesses = air_guesses(255.0, 9.81);
        assert_eq!(guesses[0].air, None);
        assert!((guesses.last().unwrap().pressure - GASEOUS_BAR).abs() < 1e-9);
        assert!(guesses
            .windows(2)
            .all(|pair| pair[0].pressure < pair[1].pressure));
    }

    #[test]
    fn readings_at_many_angles_pick_out_mars_air_and_the_mare_reads_as_mafic_again() {
        let guesses = air_guesses(206.0, 3.72);
        let truth = guesses[5];
        assert!((0.005..0.008).contains(&truth.pressure));
        let observations = read_through(&truth.infrared, &varied_ground());
        let mut known = unknown(guesses);
        update_air(&observations, &mut known);
        assert_eq!(known.likeliest(), truth);

        let mafic = |airs: &[(AirGuess, f64)]| {
            share(&posterior(&observations, 0, airs), |s| {
                s.crust == CrustGeome::Mafic
            })
        };
        assert!(mafic(&known.guesses) > 0.9);
        // a classifier that takes the air to be clear calls it something else
        assert!(mafic(&clear()) < 0.5);
    }

    #[test]
    fn readings_with_no_air_in_them_say_there_is_none() {
        let observations = read_through(&Infrared::CLEAR, &varied_ground());
        let mut known = unknown(air_guesses(206.0, 3.72));
        update_air(&observations, &mut known);
        let (low, high) = known.likely_range();
        assert_eq!((low.air, high.air), (None, None));
        assert!(known.read);
    }

    #[test]
    fn the_likely_range_runs_from_the_thinnest_to_the_thickest_air_that_holds_real_chance() {
        let mut known = unknown(air_guesses(255.0, 9.81));
        for (i, (_, chance)) in known.guesses.iter_mut().enumerate() {
            *chance = if i == 5 || i == 7 { 0.5 } else { 0.0 };
        }
        let (low, high) = known.likely_range();
        assert_eq!(low, known.guesses[5].0);
        assert_eq!(high, known.guesses[7].0);
    }
}
