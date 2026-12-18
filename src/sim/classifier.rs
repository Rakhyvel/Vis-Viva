use hecs::{Entity, World};

use crate::sim::{
    atmosphere::{rocky, Atmosphere, THINNEST_BAR},
    bodies::{greenhouse_factor, Body},
    geomes::{Geome, GeomeStack, Layer},
    optics::Infrared,
    sensor::{Band, Instrument, Observations},
};

/// any chance below this adds too much to a tile to be worked out
const NEGLIGIBLE: f64 = 1e-6;
/// Thickest air the sensors guess, about the thickness of Venus's atmo
const THICKEST_BAR: f64 = 100.0;

/// What kind of atmosphere a body might have
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirGuess {
    pub pressure: f64,
    pub temperature: f64,
    pub air: Option<Atmosphere>,
    pub infrared: Infrared,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmoHypothesis {
    pub guess: AirGuess,
    /// The chance of this hypothesis before any readings
    pub log_prior: f64,
    /// The chance of this hypothesis after the readings so far
    pub posterior: f64,
}

/// What the sensors know about the atmosphere of a body, and what gets reused from one update to a next
pub struct KnownAtmosphere {
    /// all possible hypotheses for the atmosphere
    atmo_hypos: Vec<AtmoHypothesis>,
    /// whether any sensor has read the body yet
    pub read: bool,

    /// the geome stacks for the tiles that have been read, and what each instrument reads from them
    model: StackModel,
    /// how well each class of stacks explains each tile, under each air hypothesis
    tile_likelihoods: Vec<TileLikelihood>,
    /// the air posterior that the stripes on the globe were last worked out with
    displayed_air_posterior: Vec<f64>,
    /// the tile that the next update starts fitting from
    next: usize,
}

impl KnownAtmosphere {
    pub fn unknown(body: &Body) -> Self {
        Self::guessing(air_guesses(
            body.equilibrium_temperature(),
            body.surface_gravity(),
        ))
    }

    fn guessing(guesses: Vec<AirGuess>) -> Self {
        // even prior for all the guesses
        let log_prior = -(guesses.len() as f64).ln();
        Self {
            atmo_hypos: guesses
                .into_iter()
                .map(|guess| AtmoHypothesis {
                    guess,
                    log_prior,
                    posterior: log_prior.exp(),
                })
                .collect(),
            read: false,
            model: StackModel::new(&Observations::default()),
            tile_likelihoods: vec![],
            displayed_air_posterior: vec![],
            next: 0,
        }
    }

    /// get the thinnest and thickest air guesses that are still likely
    pub fn likely_range(&self) -> (AirGuess, AirGuess) {
        const TAIL: f64 = 0.05;
        let mut below = 0.0;
        let mut low = None;
        let mut high = self.atmo_hypos[0].guess;
        for atmo_hypo in &self.atmo_hypos {
            // keep moving the top of the range until the sum passes 1-TAIL
            if below < 1.0 - TAIL {
                high = atmo_hypo.guess;
            }
            below += atmo_hypo.posterior;

            // the bottom of the range is the first guess that takes the sum past TAIL
            if low.is_none() && below > TAIL {
                low = Some(atmo_hypo.guess)
            }
        }
        (low.expect("the chances add up to one"), high)
    }

    pub fn likeliest(&self) -> AirGuess {
        self.atmo_hypos
            .iter()
            .max_by(|a, b| a.posterior.total_cmp(&b.posterior))
            .expect("gotta be at least one guess")
            .guess
    }
}

/// how well each equivalence class of geome stacks explains the readings of one tile, under each air hypo
#[derive(Clone, Default)]
struct TileLikelihood {
    /// the total weight of the tile's readings when this was worked out
    weight: f64,
    /// log P(readings | class, air), for each air hypothesis and then each class
    class_log_likelihoods: Vec<Vec<f64>>,
    /// log P(readings | air) for each air hypo
    evidence: Vec<f64>,
}

/// Get every possible guess the sensors could give for a body
fn air_guesses(t_eq: f64, gravity: f64) -> Vec<AirGuess> {
    const STEPS: usize = 25;

    let none = AirGuess {
        pressure: 0.0,
        temperature: t_eq,
        air: None,
        infrared: Infrared::CLEAR,
    };
    std::iter::once(none)
        .chain((0..=STEPS).map(|i| {
            let pressure =
                THINNEST_BAR * (THICKEST_BAR / THINNEST_BAR).powf(i as f64 / STEPS as f64);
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

/// A set of geome stacks, that read the same for the sensor
#[derive(Debug, Clone, Copy, PartialEq)]
struct StackClass {
    /// index in `StackModel::stacks` if one stack of the class
    representative: usize,
    /// how many stacks the class holds
    cardinality: f64,
}

/// every possible geome stack a tile could have, what each instrument reads from each stack, which stacks look alike
struct StackModel {
    stacks: Vec<GeomeStack>,
    /// for each instrument, the bands it reads from each stack. Same order as `stacks`
    signatures: Vec<(Instrument, Vec<Vec<Band>>)>,
    equiv_class: Vec<StackClass>,
    /// index into `equiv_class` of the class of each stack
    class_of_stack: Vec<usize>,
}

impl StackModel {
    fn new(observations: &Observations) -> Self {
        let stacks = GeomeStack::all();
        // the signatures that instruments read from each stack
        let signatures: Vec<(Instrument, Vec<Vec<Band>>)> = observations
            .0
            .keys()
            .map(|&instrument| {
                let bands = stacks
                    .iter()
                    .map(|stack| instrument.signature(stack))
                    .collect();
                (instrument, bands)
            })
            .collect();

        // Setup the stack equivalence classes
        let mut equiv_class: Vec<StackClass> = vec![];
        let mut class_of_stack = Vec::with_capacity(stacks.len());
        for s in 0..stacks.len() {
            let reads_the_same = |class: &StackClass| {
                signatures
                    .iter()
                    .all(|(_, bands)| bands[class.representative] == bands[s])
            };
            match equiv_class.iter().position(reads_the_same) {
                // already seen this stack, put it in the rep's class
                Some(rep) => {
                    equiv_class[rep].cardinality += 1.0;
                    class_of_stack.push(rep);
                }

                // new stack, setup new class for it
                None => {
                    class_of_stack.push(equiv_class.len());
                    equiv_class.push(StackClass {
                        representative: s,
                        cardinality: 1.0,
                    })
                }
            }
        }
        Self {
            stacks,
            signatures,
            equiv_class,
            class_of_stack,
        }
    }

    fn is_built_for(&self, observations: &Observations) -> bool {
        let lengths_match = self.signatures.len() == observations.0.len();
        // the observations don't contain a strange new instrument
        let instruments_match = self
            .signatures
            .iter()
            .all(|(instrument, _)| observations.0.contains_key(instrument));

        lengths_match && instruments_match
    }

    fn prior(&self) -> Vec<(GeomeStack, f64)> {
        // same chance for each stack, before any readings
        let even = 1.0 / self.stacks.len() as f64;
        self.stacks.iter().map(|&stack| (stack, even)).collect()
    }
}

/// get the probablity of the observations for each air hypothesis, then each class of stacks
fn class_log_likelihoods(
    model: &StackModel,
    observations: &Observations,
    tile: u32,
    atmo_hypo: &[AtmoHypothesis],
) -> Vec<Vec<f64>> {
    atmo_hypo
        .iter()
        .map(|atmo_hypo| log_likelihood(model, observations, tile, atmo_hypo))
        .collect()
}

/// Calculate P(stack | readings) for every stack
fn marginalize_air(
    class_log_likelihoods: &[Vec<f64>],
    model: &StackModel,
    atmo_hypos: &[AtmoHypothesis],
) -> Vec<(GeomeStack, f64)> {
    // start off with zero probability in each class
    let mut class_chances = vec![0.0; model.equiv_class.len()];

    // check each possible atmosphere
    for (log_likelihoods, atmo_hypo) in class_log_likelihoods.iter().zip(atmo_hypos) {
        if atmo_hypo.posterior < NEGLIGIBLE {
            continue; // air hypo not likely enough to be worth it
        }

        // calc the probability of each class, giving more weight to larger classes
        let log_joint: Vec<f64> = log_likelihoods
            .iter()
            .zip(&model.equiv_class)
            .map(|(log, class)| log + class.cardinality.ln())
            .collect();

        // increment the total probability for each class
        for (total, p) in class_chances.iter_mut().zip(normalized(&log_joint)) {
            *total += atmo_hypo.posterior * p;
        }
    }

    // the skipped hypos leave the total a little short of one, so scale it back up
    let total: f64 = class_chances.iter().sum();
    model
        .stacks
        .iter()
        .zip(&model.class_of_stack)
        .map(|(&stack, &c)| {
            let class = model.equiv_class[c];
            (stack, class_chances[c] / (class.cardinality * total))
        })
        .collect()
}

/// Calculate log P(readings | class, air) for each class of stacks, under one air hypothesis
fn log_likelihood(
    model: &StackModel,
    observations: &Observations,
    tile: u32,
    atmo_hypo: &AtmoHypothesis,
) -> Vec<f64> {
    let air = &atmo_hypo.guess.infrared;
    let mut logs = vec![0.0; model.equiv_class.len()];

    // process each instrument
    for (instrument, bands) in &model.signatures {
        let seen = &observations.0[instrument][tile as usize];
        if seen.weight == 0.0 {
            continue;
        }

        let sensor_noise = instrument.noise().powi(2) / seen.weight;
        // what the sensor reads over a ground that reflects nothing
        let a = air.through(&vec![0.0; seen.mean.len()], seen.airmass);
        // how much more the sensor reads over a ground that reflects it all
        let b: Vec<f64> = air
            .through(&vec![1.0; seen.mean.len()], seen.airmass)
            .iter()
            .zip(&a)
            .map(|(top, a)| top - a)
            .collect();

        for (log, class) in logs.iter_mut().zip(&model.equiv_class) {
            let signature = &bands[class.representative];
            for (i, (band, z)) in signature.iter().zip(&seen.mean).enumerate() {
                // predict what the sensor should read when looking through the air
                let mean = a[i] + b[i] * band.mean;
                // the noise we'd get from the surface and just from the sensor
                let variance = (b[i] * band.sigma).powi(2) + sensor_noise;
                let innovation = z - mean;
                // the log of the Gaussian density, without the class bias
                *log -= 0.5 * (innovation.powi(2) / variance + variance.ln());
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

/// Calculate log P(readings | air), as the log of the likelihood averaged over every stack
fn log_mean_exp(logs: &[f64], classes: &[StackClass]) -> f64 {
    // for numerical accuracy
    let best = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let sum: f64 = logs
        .iter()
        .zip(classes)
        .map(|(log, class)| class.cardinality * (log - best).exp())
        .sum();
    let num_stacks: f64 = classes.iter().map(|class| class.cardinality).sum();
    // the average (shifted by best)
    best + (sum / num_stacks).ln()
}

/// Work out the likelihoods of the tiles who get new readings
fn refit(observations: &Observations, known: &mut KnownAtmosphere) -> Vec<u32> {
    // the most tiles that one update fits
    const MOST_FITS: usize = 64;

    // get the number of msrs from the most prolific instrument
    let count = observations.0.values().map(Vec::len).max().unwrap_or(0);

    // a new instrument changes which stacks look alike
    if !known.model.is_built_for(observations) {
        // start the model and every likelihood over
        known.model = StackModel::new(observations);
        known.tile_likelihoods.clear();
    }
    known
        .tile_likelihoods
        .resize(count, TileLikelihood::default());

    let mut changed = vec![];
    for step in 0..count {
        let tile = (known.next + step) % count; // pick up at the next tile
        let weight: f64 = observations
            .0
            .values()
            .map(|tiles| tiles[tile].weight)
            .sum();
        if weight == known.tile_likelihoods[tile].weight {
            continue;
        }
        let likelihoods =
            class_log_likelihoods(&known.model, observations, tile as u32, &known.atmo_hypos);
        let fit = &mut known.tile_likelihoods[tile];
        fit.evidence = likelihoods
            .iter()
            .map(|logs| log_mean_exp(logs, &known.model.equiv_class))
            .collect();
        fit.class_log_likelihoods = likelihoods;
        fit.weight = weight;
        changed.push(tile as u32);
        if changed.len() == MOST_FITS {
            // leave it to the next update to start from where this one stopped
            known.next = (tile + 1) % count;
            break;
        }
    }
    changed
}

/// update the air posterior from every tile read so far
fn update_air(observations: &Observations, known: &mut KnownAtmosphere) -> Vec<u32> {
    let changed = refit(observations, known);
    let seen: Vec<&TileLikelihood> = known
        .tile_likelihoods
        .iter()
        .filter(|fit| fit.weight > 0.0)
        .collect();
    known.read = !seen.is_empty();

    // get the log likelihood for each air hypothesis, given all the seen tiles
    let log_posterior: Vec<f64> = known
        .atmo_hypos
        .iter()
        .enumerate()
        .map(|(h, atmo_hypo)| {
            atmo_hypo.log_prior + seen.iter().map(|fit| fit.evidence[h]).sum::<f64>()
        })
        .collect();

    // update each air hypothesis's probability
    for (atmo_hypo, p) in known.atmo_hypos.iter_mut().zip(normalized(&log_posterior)) {
        atmo_hypo.posterior = p;
    }

    changed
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
    // only change the stripe if the probability changes by this much
    const STEADY: f64 = 1e-3;

    let observations = world
        .get::<&Observations>(body)
        .expect("every body has Observations");
    let mut air = world
        .get::<&mut KnownAtmosphere>(body)
        .expect("every body with tiles has a KnownAtmosphere");
    let mut known = world
        .get::<&mut KnownGeomes>(body)
        .expect("every body has KnownGeomes");
    // The stacks, air and prior are the same for every tile
    // let stacks = Stacks::new(&observations);
    let changed = update_air(&observations, &mut air);
    let prior = air.model.prior();

    let new_probs = air.displayed_air_posterior.len() != air.atmo_hypos.len();
    let big_change = air
        .atmo_hypos
        .iter()
        .zip(&air.displayed_air_posterior)
        .any(|(atmo_hypo, then)| (atmo_hypo.posterior - then).abs() > STEADY);
    let tiles: Vec<u32> = if new_probs || big_change {
        // redo all the stripes, all the tiles have changed, the world is in chaos
        air.displayed_air_posterior = air
            .atmo_hypos
            .iter()
            .map(|atmo_hypo| atmo_hypo.posterior)
            .collect();
        (0..known.0.len() as u32).collect()
    } else {
        changed
    };

    // update the changed tile's stripes
    for tile in tiles {
        known.0[tile as usize] = match air.tile_likelihoods.get(tile as usize) {
            Some(fit) if fit.weight > 0.0 => layers(
                &marginalize_air(&fit.class_log_likelihoods, &air.model, &air.atmo_hypos),
                &prior,
            ),
            _ => Layer::ALL.map(|_| Knowledge::Unmapped),
        }
    }
}

fn layers(chances: &[(GeomeStack, f64)], prior: &[(GeomeStack, f64)]) -> [Knowledge; 3] {
    Layer::ALL.map(|layer| {
        let geomes = marginal(chances, layer);
        if is_same(&geomes, &marginal(&prior, layer)) {
            // reading didn't change prior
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
    let each_in = |from: &[(Geome, f64)], to: &[(Geome, f64)]| {
        from.iter().all(|(geome, p)| {
            to.iter()
                .any(|(other, q)| other == geome && (p - q).abs() < SAME)
        })
    };
    each_in(a, b) && each_in(b, a)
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

    fn posterior(
        observations: &Observations,
        tile: u32,
        atmo_hypos: &[AtmoHypothesis],
    ) -> Vec<(GeomeStack, f64)> {
        let model = StackModel::new(observations);
        let likelihoods = class_log_likelihoods(&model, observations, tile, atmo_hypos);
        marginalize_air(&likelihoods, &model, atmo_hypos)
    }

    fn clear() -> Vec<AtmoHypothesis> {
        vec![AtmoHypothesis {
            guess: air_guesses(250.0, 9.81)[0],
            log_prior: 0.0,
            posterior: 1.0,
        }]
    }

    /// Get what the sensors know about each layer of tile `tile`, in order of `Layer::ALL`
    pub fn tile_knowledge(
        observations: &Observations,
        tile: u32,
        atmo_hypos: &[AtmoHypothesis],
        prior: &[(GeomeStack, f64)],
    ) -> [Knowledge; 3] {
        let mapped = observations
            .0
            .values()
            .any(|tiles| tiles[tile as usize].weight > 0.0);
        if !mapped {
            return Layer::ALL.map(|_| Knowledge::Unmapped);
        }
        layers(&posterior(observations, tile, atmo_hypos), prior)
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
        let air = KnownAtmosphere::guessing(vec![clear()[0].guess]);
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

    /// Weighs up the air guesses of `known` from all of `observations` at once
    fn weigh_air(observations: &Observations, known: &mut KnownAtmosphere) {
        update_air(observations, known);
    }

    #[test]
    fn the_guesses_go_from_no_air_to_the_thickest_air_that_still_shows_tiles() {
        let guesses = air_guesses(255.0, 9.81);
        assert_eq!(guesses[0].air, None);
        assert!((guesses.last().unwrap().pressure - THICKEST_BAR).abs() < 1e-9);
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
        let mut known = KnownAtmosphere::guessing(guesses);
        weigh_air(&observations, &mut known);
        assert_eq!(known.likeliest(), truth);

        let mafic = |atmo_hypos: &[AtmoHypothesis]| {
            share(&posterior(&observations, 0, atmo_hypos), |s| {
                s.crust == CrustGeome::Mafic
            })
        };
        assert!(mafic(&known.atmo_hypos) > 0.9);
        // a classifier that takes the air to be clear calls it something else
        assert!(mafic(&clear()) < 0.5);
    }

    #[test]
    fn readings_with_no_air_in_them_say_there_is_none() {
        let observations = read_through(&Infrared::CLEAR, &varied_ground());
        let mut known = KnownAtmosphere::guessing(air_guesses(206.0, 3.72));
        weigh_air(&observations, &mut known);
        let (low, high) = known.likely_range();
        assert_eq!((low.air, high.air), (None, None));
        assert!(known.read);
    }

    #[test]
    fn the_likely_range_runs_from_the_thinnest_to_the_thickest_air_that_holds_real_chance() {
        let mut known = KnownAtmosphere::guessing(air_guesses(255.0, 9.81));
        for (i, atmo_hypo) in known.atmo_hypos.iter_mut().enumerate() {
            atmo_hypo.posterior = if i == 5 || i == 7 { 0.5 } else { 0.0 };
        }
        let (low, high) = known.likely_range();
        assert_eq!(low, known.atmo_hypos[5].guess);
        assert_eq!(high, known.atmo_hypos[7].guess);
    }

    #[test]
    fn working_out_only_the_tiles_with_new_readings_matches_working_out_every_tile() {
        let ground = [
            (
                stack(Some(SurfaceGeome::ImpactEjecta), CrustGeome::Mafic),
                2.0,
            ),
            (
                stack(Some(SurfaceGeome::Regolith), CrustGeome::Basaltic),
                2.0,
            ),
        ];
        // a body whose first tile has `first` passes over it
        let body_with = |first: f64| {
            let mut observations = read_through(&Infrared::CLEAR, &ground);
            observations.0.get_mut(&Instrument::IrSpectrometer).unwrap()[0].weight = first * PASS;
            let air = KnownAtmosphere::guessing(vec![clear()[0].guess]);
            (observations, KnownGeomes::unmapped(2), air)
        };
        let mut world = World::new();
        let body = world.spawn(body_with(1.0));
        update_known_geomes(&world, body);
        let known = |world: &World, entity| world.get::<&KnownGeomes>(entity).unwrap().0.clone();
        let once = known(&world, body);
        world
            .get::<&mut Observations>(body)
            .unwrap()
            .0
            .get_mut(&Instrument::IrSpectrometer)
            .unwrap()[0]
            .weight = 100.0 * PASS;
        update_known_geomes(&world, body);
        let fresh = world.spawn(body_with(100.0));
        update_known_geomes(&world, fresh);
        assert_ne!(known(&world, body), once);
        assert_eq!(known(&world, body), known(&world, fresh));
    }

    #[test]
    fn two_lists_are_the_same_only_if_each_holds_every_geome_of_the_other() {
        let mafic = (Geome::Crust(CrustGeome::Mafic), 0.5);
        let ice = (Geome::Crust(CrustGeome::Ice), 0.5);
        assert!(is_same(&[mafic, ice], &[ice, mafic]));
        assert!(!is_same(&[mafic], &[mafic, ice]));
        assert!(!is_same(&[mafic, ice], &[mafic]));
    }

    #[test]
    fn with_no_readings_every_stack_is_in_one_class() {
        let model = StackModel::new(&Observations::default());
        assert_eq!(model.equiv_class.len(), 1);
        assert_eq!(model.equiv_class[0].cardinality, model.stacks.len() as f64);
    }

    #[test]
    fn the_ir_spectrometer_cannot_tell_mantles_apart_so_every_class_holds_all_of_them() {
        let model = StackModel::new(&fresh_mare(1.0));
        let mantles = MantleGeome::ALL.len() as f64;
        assert!(model
            .equiv_class
            .iter()
            .all(|class| class.cardinality % mantles == 0.0));
        let total: f64 = model
            .equiv_class
            .iter()
            .map(|class| class.cardinality)
            .sum();
        assert_eq!(total, model.stacks.len() as f64);
    }

    #[test]
    fn with_no_readings_the_air_posterior_is_the_prior() {
        let mut known = KnownAtmosphere::guessing(air_guesses(255.0, 9.81));
        // make one guess twice as likely as the others before any readings
        known.atmo_hypos[3].log_prior += 2.0f64.ln();
        update_air(&Observations::default(), &mut known);
        let atmo_hypos = &known.atmo_hypos;
        assert!((atmo_hypos[3].posterior / atmo_hypos[4].posterior - 2.0).abs() < 1e-9);
    }
}
