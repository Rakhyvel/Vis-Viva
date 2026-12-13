use std::collections::HashMap;

///! Positions and celestial ancestry
use hecs::{Entity, World};
use nalgebra_glm::{vec3, DVec3};

use crate::{
    astro::{epoch::EphemerisTime, state::State, units::SUN_MU},
    sim::{
        bodies::{Body, Spin},
        docking::Docking,
        world_position::WorldPosition,
    },
};

/// Component relating an entity to a parent body
#[derive(Debug, Clone, Copy)]
pub struct ParentBody {
    pub id: Entity,
}

/// An entity with a name
#[derive(Debug, Clone)]
pub struct Named {
    pub name: String,
}

/// Holds a craft on the surface of its parent body
pub struct Landed {
    /// The position of the craft, in the parents rotating reference frame
    pub offset: DVec3,
    /// The tile index below the craft, in the `TileMap` of the parent body
    pub tile: u32,
}

/// Updates planets based on their on-rails orbits around their parent bodies
pub fn orbit_system(world: &mut World, now: EphemerisTime) {
    // Build parent -> children map
    let mut children: HashMap<Entity, Vec<Entity>> = HashMap::new();

    for (entity, (parent, _, _)) in world
        .query::<(&ParentBody, &State, &WorldPosition)>()
        .iter()
    {
        children.entry(parent.id).or_default().push(entity);
    }

    // Collect all entities with WorldPosition
    let mut has_parent = HashMap::new();
    for (entity, parent) in world.query::<&ParentBody>().iter() {
        has_parent.insert(entity, parent.id);
    }

    // Find roots (entities without parent)
    let mut roots = Vec::new();
    for (entity, (_world_pos, body)) in world.query::<(&WorldPosition, &Body)>().iter() {
        if !has_parent.contains_key(&entity) {
            roots.push((entity, body.mu));
        }
    }

    // Kick off from roots
    for (root, mu) in roots {
        let root_pos = vec3(0.0, 0.0, 0.0);
        propagate(world, &children, root, root_pos, mu, now);
    }
}

/// Update the WorldPosition of an entity who is in orbit around some central body.
/// `entity` must have `WorldPosition` assigned.
fn propagate(
    world: &World,
    children: &HashMap<Entity, Vec<Entity>>,
    entity: Entity,
    parent_pos: DVec3,
    parent_mu: f64,
    t: EphemerisTime,
) {
    let mut world_pos = world
        .get::<&mut WorldPosition>(entity)
        .expect("`entity` must have WorldPosition to update");

    let local_offset = if let Ok(orbit) = world.get::<&State>(entity) {
        match orbit.propagate(t, parent_mu) {
            Ok(s) => s.r,
            Err(_) => return,
        }
    } else {
        vec3(0.0, 0.0, 0.0)
    };

    let new_world = parent_pos + local_offset;
    world_pos.pos = new_world;

    drop(world_pos);

    if let Some(kids) = children.get(&entity) {
        let mu = world.get::<&Body>(entity).map(|b| b.mu).unwrap_or(0.0);
        for &child in kids {
            propagate(world, children, child, new_world, mu, t);
        }
    }
}

/// Updates craft to be on the surface of their planet
pub fn landed_system(world: &mut World) {
    let mut pos_map = HashMap::new();
    for (entity, (world_pos, spin)) in world.query::<(&WorldPosition, &Spin)>().iter() {
        pos_map.insert(entity, (world_pos.pos, *spin));
    }

    for (_entity, (world_pos, parent, landed)) in
        world.query_mut::<(&mut WorldPosition, &ParentBody, &Landed)>()
    {
        let (parent_pos, spin) = pos_map
            .get(&parent.id)
            .expect("landed craft's parent body must have a WorldPositon and a Spin");
        world_pos.pos = parent_pos + spin.to_space(landed.offset);
    }
}

/// Updates craft to be right on their station's position
pub fn docked_position_system(world: &mut World) {
    let mut pos_map = HashMap::new();
    for (entity, world_pos) in world.query::<&WorldPosition>().iter() {
        pos_map.insert(entity, world_pos.pos);
    }

    for (_, (world_pos, docking)) in world.query_mut::<(&mut WorldPosition, &Docking)>() {
        let host_pos = pos_map
            .get(&docking.host)
            .expect("docked craft's host must have a WorldPositon");
        world_pos.pos = *host_pos;
    }
}

pub fn get_ancestor(world: &World, entity: Entity) -> Option<Entity> {
    let mut child = entity;
    loop {
        let parent = world.get::<&ParentBody>(child).ok()?; // if sun, this will return None (sun has no parent)
        let parent_body = world.get::<&Body>(parent.id).ok()?;
        if parent_body.mu == SUN_MU {
            return Some(child);
        }
        child = parent.id;
    }
}

pub fn ancestor_chain(world: &World, mut selected: Entity) -> Vec<Entity> {
    let mut ancestors = vec![];

    // Who is that man in my family who said I'll fail?
    while let Ok(docking) = world.get::<&Docking>(selected) {
        ancestors.push(docking.host);
        selected = docking.host;
    }

    // finish eating, and come back again!
    while let Ok(parent) = world.get::<&ParentBody>(selected) {
        ancestors.push(parent.id);
        selected = parent.id;
    }

    // maybe your food is talking to you!
    ancestors
}

pub fn set_orbit(world: &mut World, craft: Entity, new_craft_orbit: State, new_parent: Entity) {
    world.remove_one::<State>(craft).ok();
    world
        .insert(craft, (new_craft_orbit, ParentBody { id: new_parent }))
        .expect("The craft doesn't exist!");
}

/// turn every Body to where it is at `now`
pub fn spin_system(world: &mut World, now: EphemerisTime) {
    for (_, (body, spin)) in world.query_mut::<(&Body, &mut Spin)>() {
        *spin = body.spin_at(now)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use super::*;

    #[test]
    fn a_landed_craft_stays_on_its_spot_as_the_body_turns() {
        let mut world = World::new();
        let body = world.spawn((
            WorldPosition {
                pos: vec3(10.0, 0.0, 0.0),
            },
            Spin { angle: FRAC_PI_2 },
        ));
        let craft = world.spawn((
            WorldPosition {
                pos: DVec3::zeros(),
            },
            ParentBody { id: body },
            Landed {
                offset: vec3(1.0, 0.0, 0.0),
                tile: 0,
            },
        ));
        landed_system(&mut world);
        let pos = world.get::<&WorldPosition>(craft).unwrap().pos;
        assert!((pos - vec3(10.0, 1.0, 0.0)).norm() < 1e-12);
    }
}
