use hecs::{Entity, World};

use crate::sim::{
    atmosphere::{rocky, Atmosphere, THINNEST_BAR},
    bodies::{greenhouse_factor, Body},
    geomes::{Geome, GeomeStack, Layer},
    magnetics::Magnetics,
    optics::AirColumn,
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
    pub column: AirColumn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmoHypothesis {
    pub guess: AirGuess,
    /// The chance of this hypothesis before any readings
    pub log_prior: f64,
    /// The chance of this hypothesis after the readings so far
    pub posterior: f64,
}

/// What the sensors know about the composition a body, and what gets reused from one update to a next
pub struct Survey {
    /// all possible hypotheses for the atmosphere
    atmo_hypos: Vec<AtmoHypothesis>,
    /// whether any sensor has read the body yet
    pub read: bool,
    magnetics: Magnetics,
    candidates: Vec<GeomeStack>,

    /// the geome stacks for the tiles that have been read, and what each instrument reads from them
    model: StackModel,
    /// how well each class of stacks explains each tile, under each air hypothesis
    tile_likelihoods: Vec<TileLikelihood>,
    /// the air posterior that the stripes on the globe were last worked out with
    displayed_air_posterior: Vec<f64>,
    /// the tile that the next update starts fitting from
    next: usize,
}

impl Survey {
    pub fn unknown(body: &Body, magnetics: Magnetics, candidates: Vec<GeomeStack>) -> Self {
        Self::guessing(
            air_guesses(body.equilibrium_temperature(), body.surface_gravity()),
            magnetics,
            candidates,
        )
    }

    fn guessing(guesses: Vec<AirGuess>, magnetics: Magnetics, candidates: Vec<GeomeStack>) -> Self {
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
            magnetics,
            model: StackModel::new(&Observations::default(), &magnetics, &candidates),
            candidates,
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
    /// the revision of the tile in `Observations` when this was calculated
    revision: u64,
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
        column: AirColumn::CLEAR,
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
                column: AirColumn::of(&air, gravity),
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
    fn new(observations: &Observations, magnetics: &Magnetics, candidates: &[GeomeStack]) -> Self {
        let stacks = candidates.to_vec();
        // the signatures that instruments read from each stack
        let signatures: Vec<(Instrument, Vec<Vec<Band>>)> = observations
            .instruments()
            .map(|instrument| {
                let bands = stacks
                    .iter()
                    .map(|stack| instrument.signature_on(stack, magnetics))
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
        let lengths_match = self.signatures.len() == observations.instruments().count();
        // the observations don't contain a strange new instrument
        let instruments_match = self
            .signatures
            .iter()
            .all(|(instrument, _)| observations.of(*instrument).is_some());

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
    let air = &atmo_hypo.guess.column;
    let mut logs = vec![0.0; model.equiv_class.len()];

    // process each instrument
    for (instrument, bands) in &model.signatures {
        let seen = &observations
            .of(*instrument)
            .expect("model is built for the instruments that read the body")[tile as usize];
        if seen.weight == 0.0 {
            continue;
        }

        let sensor_noise = instrument.noise().powi(2) / seen.weight;
        let effects = instrument.through_air(air, seen.airmass);

        for (log, class) in logs.iter_mut().zip(&model.equiv_class) {
            let signature = &bands[class.representative];
            for ((band, z), effect) in signature.iter().zip(&seen.mean).zip(&effects) {
                // predict what the sensor should read when looking through the air
                let mean = effect.offset + effect.gain * band.mean;
                // the noise we'd get from the surface and just from the sensor
                let variance = (effect.gain * band.sigma).powi(2) + sensor_noise;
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
fn refit(observations: &Observations, known: &mut Survey) -> Vec<u32> {
    // the most tiles that one update fits
    const MOST_FITS: usize = 64;

    let num_tiles = observations.tiles();

    // a new instrument changes which stacks look alike
    if !known.model.is_built_for(observations) {
        // start the model and every likelihood over
        known.model = StackModel::new(observations, &known.magnetics, &known.candidates);
        known.tile_likelihoods.clear();
    }
    known
        .tile_likelihoods
        .resize(num_tiles, TileLikelihood::default());

    let mut changed = vec![];
    for step in 0..num_tiles {
        let tile = (known.next + step) % num_tiles; // pick up at the next tile
        let revision = observations.revision(tile);
        if revision == known.tile_likelihoods[tile].revision {
            continue; // skip tile that hasn't been re-observed
        }
        let likelihoods =
            class_log_likelihoods(&known.model, observations, tile as u32, &known.atmo_hypos);
        let fit = &mut known.tile_likelihoods[tile];
        fit.evidence = likelihoods
            .iter()
            .map(|logs| log_mean_exp(logs, &known.model.equiv_class))
            .collect();
        fit.class_log_likelihoods = likelihoods;
        fit.revision = revision;
        changed.push(tile as u32);
        if changed.len() == MOST_FITS {
            // leave it to the next update to start from where this one stopped
            known.next = (tile + 1) % num_tiles;
            break;
        }
    }
    changed
}

/// update the air posterior from every tile read so far
fn update_air(observations: &Observations, known: &mut Survey) -> Vec<u32> {
    let changed = refit(observations, known);
    let seen: Vec<&TileLikelihood> = known
        .tile_likelihoods
        .iter()
        .filter(|fit| fit.revision > 0)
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
    /// The sensors read the tile, but the readings don't say anything about the layer
    Unknown,
    /// The chance of each geome of the layer, adding up to 1
    Chances(Vec<(Geome, f64)>),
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
        .get::<&mut Survey>(body)
        .expect("every body with tiles has a Survey");
    let mut known = world
        .get::<&mut KnownGeomes>(body)
        .expect("every body has KnownGeomes");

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

    // work out what's known about each layer of each changed tile
    for tile in tiles {
        known.0[tile as usize] = match air.tile_likelihoods.get(tile as usize) {
            Some(fit) if fit.revision > 0 => layers(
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
        let before = marginal(prior, layer);
        if before.len() > 1 && is_same(&geomes, &before) {
            // the readings left this layer as it was before any readings
            Knowledge::Unknown
        } else {
            // the readings moved this layer, or the body could only ever have had one geome there
            Knowledge::Chances(geomes)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{
        geomes::{CrustGeome, MantleGeome, SurfaceGeome},
        magnetics::{EARTH, EUROPA},
        optics::Infrared,
        sensor::Instrument,
    };

    const IR: Instrument = Instrument::IrSpectrometer;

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
        let model = StackModel::new(observations, &EUROPA, &GeomeStack::all());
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
        if observations.revision(tile as usize) == 0 {
            return Layer::ALL.map(|_| Knowledge::Unmapped);
        }
        layers(&posterior(observations, tile, atmo_hypos), prior)
    }

    #[test]
    fn a_tile_with_no_readings_could_be_any_stack() {
        let stacks = posterior(&Observations::new(1), 0, &clear());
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
        let mut observations = Observations::new(1);
        observations.add(IR, 0, &ground(stack), passes * PASS, 2.0);
        observations
    }

    /// Gives what the IR spectrometer reads from `stack` with no air and no noise
    fn ground(stack: GeomeStack) -> Vec<f64> {
        IR.signature(&stack).iter().map(|band| band.mean).collect()
    }

    /// Gives the chance of each geome, from the knowledge of a layer that the readings say something about
    fn chances_of(knowledge: &Knowledge) -> &[(Geome, f64)] {
        match knowledge {
            Knowledge::Chances(chances) => chances,
            other => panic!("expected chances, got {other:?}"),
        }
    }

    /// Gives the chance of `geome` in a list of chances
    fn chance(chances: &[(Geome, f64)], geome: Geome) -> f64 {
        chances
            .iter()
            .find(|(g, _)| *g == geome)
            .expect("every geome of the layer has a chance")
            .1
    }

    /// Gives what the sensors know about each layer of the one tile of `observations`
    fn knowledge(observations: &Observations) -> [Knowledge; 3] {
        let prior = posterior(&Observations::new(1), 0, &clear());
        tile_knowledge(observations, 0, &clear(), &prior)
    }

    #[test]
    fn a_tile_with_no_readings_is_unmapped_in_every_layer() {
        let knowledge = knowledge(&Observations::new(1));
        assert!(knowledge.iter().all(|k| *k == Knowledge::Unmapped));
    }

    #[test]
    fn one_pass_over_fresh_mare_makes_mafic_the_likeliest_crust_and_basaltic_the_next() {
        let [_, crust, _] = knowledge(&fresh_mare(1.0));
        let mut chances = chances_of(&crust).to_vec();
        chances.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert_eq!(chances[0].0, Geome::Crust(CrustGeome::Mafic));
        assert_eq!(chances[1].0, Geome::Crust(CrustGeome::Basaltic));
        let total: f64 = chances.iter().map(|(_, p)| p).sum();
        assert!((total - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bare_crust_and_fresh_ejecta_look_alike_so_each_gets_half_the_surface() {
        let [surface, _, _] = knowledge(&fresh_mare(10.0));
        let chances = chances_of(&surface);
        assert!((chance(chances, Geome::Surface(None)) - 0.5).abs() < 1e-9);
        let ejecta = Geome::Surface(Some(SurfaceGeome::ImpactEjecta));
        assert!((chance(chances, ejecta) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn the_mantle_is_unknown_to_the_ir_spectrometer() {
        let [_, _, mantle] = knowledge(&fresh_mare(10.0));
        assert_eq!(mantle, Knowledge::Unknown);
    }

    #[test]
    fn frost_hides_the_crust_so_the_crust_is_unknown() {
        let frost = GeomeStack {
            surface: Some(SurfaceGeome::WaterIce),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let [surface, crust, _] = knowledge(&reads_like(frost, 10.0));
        let frost_chance = chance(
            chances_of(&surface),
            Geome::Surface(Some(SurfaceGeome::WaterIce)),
        );
        assert!(frost_chance > 0.99);
        assert_eq!(crust, Knowledge::Unknown);
    }

    #[test]
    fn updating_a_body_brings_its_known_geomes_up_to_date() {
        let mut world = World::new();
        let air = Survey::guessing(vec![clear()[0].guess], EUROPA, GeomeStack::all());
        let body = world.spawn((fresh_mare(10.0), KnownGeomes::unmapped(1), air));
        update_known_geomes(&world, body);
        let known = world.get::<&KnownGeomes>(body).unwrap();
        assert!(matches!(known.0[0][1], Knowledge::Chances(_)));
        assert_eq!(known.0[0][2], Knowledge::Unknown);
    }

    #[test]
    fn a_layer_of_known_geomes_is_that_slot_of_every_tile() {
        let known = KnownGeomes(vec![
            [Knowledge::Unmapped, Knowledge::Unknown, Knowledge::Unmapped],
            [Knowledge::Unknown, Knowledge::Unmapped, Knowledge::Unmapped],
        ]);
        let crust: Vec<&Knowledge> = known.layer(Layer::Crust).collect();
        assert_eq!(crust, [&Knowledge::Unknown, &Knowledge::Unmapped]);
    }

    fn stack(surface: Option<SurfaceGeome>, crust: CrustGeome) -> GeomeStack {
        GeomeStack {
            surface,
            crust,
            mantle: MantleGeome::Rock,
        }
    }

    /// Make the observations of tiles that each read exactly like their stack seen through `air`, at their own airmass
    fn read_through(air: &Infrared, tiles: &[(GeomeStack, f64)]) -> Observations {
        let mut observations = Observations::new(tiles.len());
        for (tile, &(stack, airmass)) in tiles.iter().enumerate() {
            let reading = air.through(&ground(stack), airmass);
            observations.add(IR, tile as u32, &reading, 10.0 * PASS, airmass);
        }
        observations
    }

    /// Gets four kinds of ground, each read at four angles, with fresh mare straight down first
    fn varied_ground() -> Vec<(GeomeStack, f64)> {
        let kinds = [
            stack(Some(SurfaceGeome::ImpactEjecta), CrustGeome::Mafic),
            stack(Some(SurfaceGeome::Regolith), CrustGeome::Basaltic),
            stack(None, CrustGeome::Felsic),
            stack(Some(SurfaceGeome::Regolith), CrustGeome::Anorthositic),
        ];
        (0..16)
            .map(|i| (kinds[i % 4], [2.0, 3.0, 5.0, 8.0][i / 4]))
            .collect()
    }

    /// Weighs up the air guesses of `known` from all of `observations` at once
    fn weigh_air(observations: &Observations, known: &mut Survey) {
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
        let observations = read_through(&truth.column.infrared, &varied_ground());
        let mut known = Survey::guessing(guesses, EUROPA, GeomeStack::all());
        weigh_air(&observations, &mut known);
        assert_eq!(known.likeliest(), truth);

        let mafic = |atmo_hypos: &[AtmoHypothesis]| {
            share(&posterior(&observations, 0, atmo_hypos), |s| {
                s.crust == CrustGeome::Mafic
            })
        };
        assert!(mafic(&known.atmo_hypos) > 0.5);
        // a classifier that takes the air to be clear calls it something else
        assert!(mafic(&clear()) < 0.5);
    }

    #[test]
    fn readings_with_no_air_in_them_say_there_is_none() {
        let observations = read_through(&Infrared::CLEAR, &varied_ground());
        let mut known = Survey::guessing(air_guesses(206.0, 3.72), EUROPA, GeomeStack::all());
        weigh_air(&observations, &mut known);
        let (low, high) = known.likely_range();
        assert_eq!((low.air, high.air), (None, None));
        assert!(known.read);
    }

    #[test]
    fn the_likely_range_runs_from_the_thinnest_to_the_thickest_air_that_holds_real_chance() {
        let mut known = Survey::guessing(air_guesses(255.0, 9.81), EUROPA, GeomeStack::all());
        for (i, atmo_hypo) in known.atmo_hypos.iter_mut().enumerate() {
            atmo_hypo.posterior = if i == 5 || i == 7 { 0.5 } else { 0.0 };
        }
        let (low, high) = known.likely_range();
        assert_eq!(low, known.atmo_hypos[5].guess);
        assert_eq!(high, known.atmo_hypos[7].guess);
    }

    #[test]
    fn working_out_only_the_tiles_with_new_readings_matches_working_out_every_tile() {
        let mare = stack(Some(SurfaceGeome::ImpactEjecta), CrustGeome::Mafic);
        let dust = stack(Some(SurfaceGeome::Regolith), CrustGeome::Basaltic);
        // a body whose first tile has `first` passes over it, and whose second has 10
        let body_with = |first: f64| {
            let mut observations = Observations::new(2);
            observations.add(IR, 0, &ground(mare), first * PASS, 2.0);
            observations.add(IR, 1, &ground(dust), 10.0 * PASS, 2.0);
            let air = Survey::guessing(vec![clear()[0].guess], EUROPA, GeomeStack::all());
            (observations, KnownGeomes::unmapped(2), air)
        };
        let mut world = World::new();
        let body = world.spawn(body_with(1.0));
        update_known_geomes(&world, body);
        let known = |world: &World, entity| world.get::<&KnownGeomes>(entity).unwrap().0.clone();
        let once = known(&world, body);
        // 99 more passes over the first tile, which read the same, bring it to 100 in all
        world
            .get::<&mut Observations>(body)
            .unwrap()
            .add(IR, 0, &ground(mare), 99.0 * PASS, 2.0);
        update_known_geomes(&world, body);
        let fresh = world.spawn(body_with(100.0));
        update_known_geomes(&world, fresh);
        assert_ne!(known(&world, body), once);
        assert_eq!(known(&world, body), known(&world, fresh));
    }

    #[test]
    fn only_a_tile_with_a_new_reading_is_worked_out_again() {
        let mare = stack(Some(SurfaceGeome::ImpactEjecta), CrustGeome::Mafic);
        let mut observations = read_through(&Infrared::CLEAR, &[(mare, 2.0), (mare, 2.0)]);
        let mut known = Survey::guessing(vec![clear()[0].guess], EUROPA, GeomeStack::all());
        assert_eq!(update_air(&observations, &mut known), [0, 1]);
        assert!(update_air(&observations, &mut known).is_empty());
        observations.add(IR, 1, &ground(mare), PASS, 2.0);
        assert_eq!(update_air(&observations, &mut known), [1]);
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
        let model = StackModel::new(&Observations::default(), &EUROPA, &GeomeStack::all());
        assert_eq!(model.equiv_class.len(), 1);
        assert_eq!(model.equiv_class[0].cardinality, model.stacks.len() as f64);
    }

    #[test]
    fn the_ir_spectrometer_cannot_tell_mantles_apart_so_every_class_holds_all_of_them() {
        let model = StackModel::new(&fresh_mare(1.0), &EUROPA, &GeomeStack::all());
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
        let mut known = Survey::guessing(air_guesses(255.0, 9.81), EUROPA, GeomeStack::all());
        // make one guess twice as likely as the others before any readings
        known.atmo_hypos[3].log_prior += 2.0f64.ln();
        update_air(&Observations::default(), &mut known);
        let atmo_hypos = &known.atmo_hypos;
        assert!((atmo_hypos[3].posterior / atmo_hypos[4].posterior - 2.0).abs() < 1e-9);
    }

    #[test]
    fn neutrons_under_frost_make_ice_the_likeliest_crust() {
        let frost_on_ice = GeomeStack {
            surface: Some(SurfaceGeome::WaterIce),
            crust: CrustGeome::Ice,
            mantle: MantleGeome::Rock,
        };
        let mut observations = reads_like(frost_on_ice, 10.0);
        let neutrons = Instrument::NeutronSpectrometer;
        let counts: Vec<f64> = neutrons
            .signature(&frost_on_ice)
            .iter()
            .map(|band| band.mean)
            .collect();
        observations.add(neutrons, 0, &counts, 10.0 * PASS, 1.0);
        let [_, crust, _] = knowledge(&observations);
        assert!(chance(chances_of(&crust), Geome::Crust(CrustGeome::Ice)) > 0.99);
    }

    #[test]
    fn heat_tells_fresh_ejecta_from_bare_crust() {
        let ejecta = GeomeStack {
            surface: Some(SurfaceGeome::ImpactEjecta),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let mut observations = fresh_mare(10.0);
        let radiometer = Instrument::IrRadiometer;
        let swing: Vec<f64> = radiometer
            .signature(&ejecta)
            .iter()
            .map(|band| band.mean)
            .collect();
        observations.add(radiometer, 0, &swing, 10.0 * PASS, 1.0);
        let [surface, _, _] = knowledge(&observations);
        let ejecta_chance = chance(
            chances_of(&surface),
            Geome::Surface(Some(SurfaceGeome::ImpactEjecta)),
        );
        assert!(ejecta_chance > 0.99);
    }

    #[test]
    fn iron_in_gamma_rays_splits_mare_dust_from_basalt_dust_that_read_alike_in_ir() {
        let mare_dust = GeomeStack {
            surface: Some(SurfaceGeome::Regolith),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let mafic = |observations: &Observations| {
            share(&posterior(observations, 0, &clear()), |stack| {
                stack.crust == CrustGeome::Mafic
            })
        };
        let mut observations = reads_like(mare_dust, 10.0);
        let ir_only = mafic(&observations);
        let gamma = Instrument::GammaRaySpectrometer;
        let counts: Vec<f64> = gamma
            .signature(&mare_dust)
            .iter()
            .map(|band| band.mean)
            .collect();
        observations.add(gamma, 0, &counts, 10.0 * PASS, 1.0);
        assert!(ir_only < 0.9);
        assert!(mafic(&observations) > 0.99);
    }

    #[test]
    fn radar_alone_picks_out_ilmenite_rich_mare_crust() {
        let radar = Instrument::Radar;
        let bare_mare = GeomeStack {
            surface: None,
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let echo: Vec<f64> = radar
            .signature(&bare_mare)
            .iter()
            .map(|band| band.mean)
            .collect();
        let mut observations = Observations::new(1);
        observations.add(radar, 0, &echo, 10.0 * PASS, 1.0);
        let mafic = share(&posterior(&observations, 0, &clear()), |stack| {
            stack.crust == CrustGeome::Mafic
        });
        assert!(mafic > 0.75);
    }

    #[test]
    fn the_magnetometer_finds_the_ocean_under_an_ice_shell() {
        let magnetometer = Instrument::Magnetometer;
        let europa = GeomeStack {
            surface: None,
            crust: CrustGeome::Ice,
            mantle: MantleGeome::Ocean,
        };
        let field: Vec<f64> = magnetometer
            .signature_on(&europa, &EUROPA)
            .iter()
            .map(|band| band.mean)
            .collect();
        let mut observations = Observations::new(1);
        observations.add(magnetometer, 0, &field, 10.0 * PASS, 1.0);
        let ocean = share(&posterior(&observations, 0, &clear()), |stack| {
            stack.mantle == MantleGeome::Ocean
        });
        assert!(ocean > 0.99);
    }

    #[test]
    fn the_magnetometer_finds_a_continent_from_the_field_its_rock_keeps() {
        let magnetometer = Instrument::Magnetometer;
        let continent = GeomeStack {
            surface: None,
            crust: CrustGeome::Felsic,
            mantle: MantleGeome::Rock,
        };
        let field: Vec<f64> = magnetometer
            .signature_on(&continent, &EARTH)
            .iter()
            .map(|band| band.mean)
            .collect();
        let mut observations = Observations::new(1);
        observations.add(magnetometer, 0, &field, 10.0 * PASS, 1.0);
        let model = StackModel::new(&observations, &EARTH, &GeomeStack::all());
        let likelihoods = class_log_likelihoods(&model, &observations, 0, &clear());
        let stacks = marginalize_air(&likelihoods, &model, &clear());
        let felsic = share(&stacks, |stack| stack.crust == CrustGeome::Felsic);
        assert!(felsic > 0.99);
    }

    #[test]
    fn under_ice_the_gravimeter_finds_an_ocean() {
        let gravimeter = Instrument::Gravimeter;
        let europa = GeomeStack {
            surface: None,
            crust: CrustGeome::Ice,
            mantle: MantleGeome::Ocean,
        };
        let pull: Vec<f64> = gravimeter
            .signature(&europa)
            .iter()
            .map(|band| band.mean)
            .collect();
        let mut observations = Observations::new(1);
        observations.add(gravimeter, 0, &pull, 10.0 * PASS, 1.0);
        // basalt over rock pulls about as much, so it takes another instrument to say the crust is ice
        let stacks = posterior(&observations, 0, &clear());
        let ice = share(&stacks, |stack| stack.crust == CrustGeome::Ice);
        let ocean = share(&stacks, |stack| {
            stack.crust == CrustGeome::Ice && stack.mantle == MantleGeome::Ocean
        });
        assert!(ocean / ice > 0.99);
    }

    #[test]
    fn a_layer_with_one_candidate_is_known_before_it_tells_anything_apart() {
        let bare = GeomeStack {
            surface: None,
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let ejecta = GeomeStack {
            surface: Some(SurfaceGeome::ImpactEjecta),
            crust: CrustGeome::Mafic,
            mantle: MantleGeome::Rock,
        };
        let prior = [(bare, 0.5), (ejecta, 0.5)];
        let [surface, crust, mantle] = layers(&prior, &prior);
        assert_eq!(surface, Knowledge::Unknown);
        assert_eq!(
            crust,
            Knowledge::Chances(vec![(Geome::Crust(CrustGeome::Mafic), 1.0)])
        );
        assert_eq!(
            mantle,
            Knowledge::Chances(vec![(Geome::Mantle(MantleGeome::Rock), 1.0)])
        );
    }
}
