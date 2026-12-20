use std::collections::HashMap;

use hecs::{Entity, World};
use nalgebra_glm::vec3;
use rand::Rng;

use crate::{
    astro::{epoch::EphemerisTime, state::State, units::SUN_MU},
    generation::{
        lexicon::Lexicon,
        solar_system_gen::{self, lookalikes, Seen},
    },
    sim::{
        atmosphere::Atmosphere,
        bodies::{Body, Category, Dipole, TileMap, TileSets},
        classifier::{KnownGeomes, Survey},
        docking::{next_free_port, Docking, PortHost},
        geomes::placement::{assign, candidates},
        hierarchy::{Named, ParentBody},
        industry::{deliver_craft, Factory},
        life_support::Station,
        magnetics::Magnetics,
        parts::{id_hash, PartInventory, PartRegistry},
        propulsion::spawn_craft,
        resources::{Electrolyzer, Resource, ResourceStore, SolarPanel},
        sensor::{KnownProperties, Observations},
        world_position::WorldPosition,
    },
};

pub struct NewGame {
    pub world: World,
    pub bodies: Vec<Entity>,
    pub crafts: Vec<Entity>,
    pub station: Entity,
}

pub fn new_game(parts: &PartRegistry, tile_sets: &TileSets) -> NewGame {
    let mut rng = rand::thread_rng();
    let mut world = World::new();
    let lexicon = Lexicon::read("res/names.lex");

    let sun = spawn_body(
        &mut world,
        Body {
            category: Category::Star,
            body_radius: 110.0,
            rotation_period_hours: 25.38 * 24.0,
            rotation_0: 0.0,
            atmos_pressure: 1000000.0,
            temperature: 5778.0,
            core_mass_fraction: 0.0,
            volatiles: 0.0,
            crustal_metals: 0.0,
            tidal_heating: 0.0,
            magnetic_field: Some(Dipole {
                surface_tesla: 1e-4,
                tilt: 0.0,
            }),
            ancient_field: None,
            density: 1.0,
            mu: SUN_MU,
        },
        State::circular(0.1, EphemerisTime::new(rand::random()), 1.0),
        Named {
            name: "The Sun".into(),
        },
        None,
        None,
        tile_sets,
        &mut rng,
    );

    let mut bodies = vec![sun];
    let mut crafts = vec![];

    let mut station_parent = None;
    let (planets, starter) = solar_system_gen::generate();
    for (i, system) in planets.into_iter().enumerate() {
        let name = lexicon.generate_word(7);
        let mut seen = system.seen.iter();

        let planet_entity = spawn_body(
            &mut world,
            system.planet.0,
            system.planet.1,
            Named { name },
            Some(ParentBody { id: sun }),
            seen.next(),
            &tile_sets,
            &mut rng,
        );

        bodies.push(planet_entity);
        if i == starter {
            station_parent = Some(planet_entity)
        }

        for moon in system.moons.iter() {
            let name = lexicon.generate_word(10);
            let moon_entity = spawn_body(
                &mut world,
                moon.0,
                moon.1,
                Named { name },
                Some(ParentBody { id: planet_entity }),
                seen.next(),
                &tile_sets,
                &mut rng,
            );
            bodies.push(moon_entity);
        }
    }

    let station_parent = station_parent.expect("generator returned no station host");
    let parent_mu = world.get::<&Body>(station_parent).unwrap().mu;
    let parent_body_radius = world.get::<&Body>(station_parent).unwrap().body_radius;

    let station_payload = parts
        .all()
        .find(|p| p.id == "station_core")
        .unwrap()
        .instantiate_craft();

    let station = spawn_craft(
        station_payload,
        Named {
            name: String::from("Station"),
        },
        ParentBody { id: station_parent },
        &mut world,
    );
    let station_state = State::from_kepler(
        parent_body_radius * 16.0,
        0.2,
        0.0,
        1.5,
        0.15,
        0.15,
        EphemerisTime::new(0),
        parent_mu,
    );
    world.insert_one(station, station_state).unwrap();

    let mut starting_inventory = PartInventory {
        parts: HashMap::new(),
    };

    starting_inventory.add(id_hash("ilmenite"), 8);
    starting_inventory.add(id_hash("metal"), 8);

    world
        .insert(
            station,
            (
                Station {
                    num_crew: 2,
                    emergencies: vec![],
                },
                PortHost {
                    dock_gen: 0,
                    ports: 8,
                },
                starting_inventory,
            ),
        )
        .unwrap();
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 0,
        },
        ResourceStore {
            resource: Resource::Energy,
            amount: 4.32e8,
            capacity: 1.8e9,
            amount_et: EphemerisTime::epoch(),
        },
    ));
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 1,
        },
        SolarPanel { rated_w: 100_000.0 },
    ));
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 2,
        },
        ResourceStore {
            resource: Resource::Water,
            amount: 3800.0,
            capacity: 3800.0,
            amount_et: EphemerisTime::epoch(),
        },
    ));
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 3,
        },
        ResourceStore {
            resource: Resource::Oxygen,
            amount: 600.0,
            capacity: 600.0,
            amount_et: EphemerisTime::epoch(),
        },
    ));
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 4,
        },
        ResourceStore {
            resource: Resource::Hydrogen,
            amount: 100.0,
            capacity: 100.0,
            amount_et: EphemerisTime::epoch(),
        },
    ));
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 5,
        },
        Factory {
            current_job: None,
            power_watts: 5000.0,
            enabled: false,
            reserved_port: None,
        },
    ));
    world.spawn((
        Docking {
            host: station,
            own_port: 0,
            host_port: 6,
        },
        Electrolyzer {
            enabled: false,
            power_watts: 5_000.0,
            joules_per_kg_water: 2.52e7,
        },
    ));

    // Spawn the starter pico
    let pico_def = parts
        .get(id_hash("pico"))
        .expect("the pico is a shipped part");
    let port = next_free_port(&world, station).expect("the station has a port left for the pico");
    let pico = deliver_craft(&mut world, station, pico_def, port, EphemerisTime::epoch());
    for (_, (docking, store)) in world.query_mut::<(&Docking, &mut ResourceStore)>() {
        if docking.host == pico {
            // fill'er up
            store.amount = store.capacity
        }
    }

    crafts.push(station);
    crafts.push(pico);

    NewGame {
        world,
        bodies,
        crafts,
        station,
    }
}

fn spawn_body(
    world: &mut World,
    body: Body,
    state: State,
    named: Named,
    parent: Option<ParentBody>,
    seen: Option<&Seen>,
    tile_sets: &TileSets,
    rng: &mut impl Rng,
) -> Entity {
    let spin = body.spin_at(EphemerisTime::epoch());
    let tiles = body
        .tile_class()
        .map(|class| tile_sets.for_class(class).clone())
        .unwrap_or_default();
    let tile_map = TileMap::new(tiles);
    let known_geomes = KnownGeomes::unmapped(tile_map.tris.len());
    let observations = Observations::new(tile_map.tris.len());
    let true_geomes = assign(&body, &tile_map, rng);

    let entity = world.spawn((
        WorldPosition {
            pos: vec3(0.0, 0.0, 0.0),
        },
        named,
        state,
        body,
        spin,
        PartInventory {
            parts: HashMap::new(),
        },
        tile_map,
        true_geomes,
        known_geomes,
        observations,
        KnownProperties::default(),
    ));
    if let Some(parent) = parent {
        world.insert_one(entity, parent).unwrap()
    }
    if body.tile_class().is_some() {
        let parent = parent.expect("every body with ground orbits another").id;
        let magnetics = Magnetics::of(world, &body, &state, parent);
        let seen = seen.expect("the generator says what every body with ground looks like");
        let tile_map = world.get::<&TileMap>(entity).expect("body just spawned");
        let candidates = candidates(&lookalikes(seen), &tile_map);
        drop(tile_map);
        let survey = Survey::unknown(&body, magnetics, candidates);
        world
            .insert(entity, (survey, magnetics))
            .expect("body just spawned");
    }
    if let Some(air) = Atmosphere::of(&body) {
        world
            .insert_one(entity, air)
            .expect("the body literally just spawned");
    }
    entity
}
