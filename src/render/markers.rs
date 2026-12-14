use std::{
    collections::{HashMap, HashSet},
    f32::consts::FRAC_PI_4,
};

use apricot::{app::App, geometry::rectangle::Rectangle, render::lines::LinePath, ui::STYLE};
use hecs::{Entity, World};
use nalgebra_glm::{vec2, Vec2, Vec4};

use crate::{
    render::{
        camera::{camera_target, CameraRig},
        orbit_lines::AssociatedEntity,
        scene::{is_occluded, SceneObject},
    },
    sim::{
        bodies::Body,
        docking::Docking,
        hierarchy::{Named, ParentBody},
        life_support::Station,
        propulsion::Craft,
        world_position::WorldPosition,
    },
};

pub const MARKER_RADIUS: f32 = 5.0;
const DOT_RADIUS: f32 = 1.0;
const RING_GAP: f32 = 3.0;
const RING_STROKE: f32 = 1.5;
const CIRCLE_SIDES: u32 = 12;

const HIT_RADIUS: f32 = 12.0;
const LABEL_GAP: f32 = 4.0;

// TODO: Add more as we add them:
// - Base
// - Lander
// - Probe
// - Debris
// - Tug
// - Relay? Rover?
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkerKind {
    Body,
    Station,
    Craft,
}

impl MarkerKind {
    fn shape(self) -> (u32, f32) {
        match self {
            MarkerKind::Body => (CIRCLE_SIDES, 0.0),
            MarkerKind::Station => (4, FRAC_PI_4),
            MarkerKind::Craft => (4, 0.0),
        }
    }

    pub fn color(self) -> Vec4 {
        match self {
            MarkerKind::Body => STYLE.text_secondary,
            _ => STYLE.accent,
        }
    }

    pub fn selected_color(self) -> Vec4 {
        match self {
            MarkerKind::Body => STYLE.text,
            _ => STYLE.accent_bright,
        }
    }
}

pub fn marker_kind(world: &World, entity: Entity) -> Option<MarkerKind> {
    let e = world.entity(entity).ok()?;
    if e.has::<Body>() {
        Some(MarkerKind::Body)
    } else if !e.has::<Craft>() || e.has::<Docking>() {
        None
    } else if e.has::<Station>() {
        Some(MarkerKind::Station)
    } else {
        Some(MarkerKind::Craft)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Model,
    Marker(MarkerKind),
    /// plain celestial dot for faraway planets and moons that dont get markers
    Dot,
}

impl Look {
    /// get the polygon shape for this Look, if any
    fn shape(self, lit: bool) -> Option<(u32, f32, f32, Vec4)> {
        match self {
            Look::Model => None,
            Look::Marker(kind) => {
                let (sides, turn) = kind.shape();
                let color = if lit {
                    kind.selected_color()
                } else {
                    kind.color()
                };
                Some((sides, turn, MARKER_RADIUS, color))
            }
            Look::Dot => Some((CIRCLE_SIDES, 0.0, DOT_RADIUS, STYLE.text)),
        }
    }
}

fn look(kind: Option<MarkerKind>, orbit_shown: bool, size: f32) -> Look {
    match kind {
        Some(kind) if orbit_shown && size <= MARKER_RADIUS => Look::Marker(kind),
        _ if size < DOT_RADIUS => Look::Dot,
        _ => Look::Model,
    }
}

fn covered_by_parent(at: Vec2, parent: Option<&(Vec2, Look)>) -> bool {
    matches!(parent, Some((parent_at, Look::Marker(_))) if (*parent_at - at).norm() < 2.0 * MARKER_RADIUS)
}

fn shown_orbits(world: &World) -> HashSet<Entity> {
    world
        .query::<(&LinePath, &AssociatedEntity)>()
        .iter()
        .filter(|(_, (line, _))| line.style.color.w > 0.0) // bit of a hack but 1:1
        .map(|(_, (_, assoc))| assoc.associate)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    entity: Entity,
    at: Vec2,
    size: f32,
    look: Look,
}

impl Shown {
    fn reach(&self) -> f32 {
        self.size.max(HIT_RADIUS)
    }
}

struct MapLabel {
    /// where the label is drawn on the screen
    rect: Rectangle,
    text: String,
    color: Vec4,
}

#[derive(Default)]
pub struct Markers {
    shown: Vec<Shown>,
    labels: Vec<MapLabel>,
    selected: Option<Entity>,
    hovered: Option<Entity>,
}

impl Markers {
    pub fn update(
        &mut self,
        world: &World,
        rig: &CameraRig,
        selected: Option<Entity>,
        hovered: Option<Entity>,
        app: &App,
    ) {
        self.shown = shown_things(world, rig, selected, app);
        self.labels = place_labels(world, &self.shown, selected, hovered, app);
        self.selected = selected;
        self.hovered = hovered;
    }

    /// get the closest entity on the screen at `point` that ISNT a model
    pub fn marker_under(&self, point: Vec2) -> Option<Entity> {
        nearest(self.shown.iter().filter(|s| s.look != Look::Model), point)
    }

    /// get the closest entity on the screen at `point` that IS a model
    pub fn model_under(&self, point: Vec2) -> Option<Entity> {
        nearest(self.shown.iter().filter(|s| s.look == Look::Model), point)
    }

    pub fn render(&self, app: &App) {
        let font = app
            .renderer
            .get_font_id_from_name("font")
            .expect("font is loaded at app startup");
        for s in &self.shown {
            let is_selected = self.selected == Some(s.entity);
            let lit = is_selected || self.hovered == Some(s.entity);
            let Some((sides, turn, radius, color)) = s.look.shape(lit) else {
                continue; // the scene'll draw the model
            };
            app.renderer.fill_poly(s.at, sides, radius, turn, color);

            // draw the selection ring
            if is_selected {
                app.renderer
                    .draw_poly(s.at, sides, radius + RING_GAP, turn, RING_STROKE, color);
            }
        }

        // draw all the labels
        for label in &self.labels {
            app.renderer
                .draw_text_in(font, label.rect.pos, &label.text, label.color);
        }
    }
}

/// get the entity that's closest to `point`, or None if none are close enough
fn nearest<'a>(shown: impl Iterator<Item = &'a Shown>, point: Vec2) -> Option<Entity> {
    shown
        .map(|s| (s, (s.at - point).norm()))
        .filter(|(s, dist)| *dist <= s.reach())
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s.entity)
}

fn shown_things(world: &World, rig: &CameraRig, selected: Option<Entity>, app: &App) -> Vec<Shown> {
    let orbits = shown_orbits(world);

    // figure out which things should actually be shown
    let mut shown = vec![];
    for (entity, (world_pos, _object)) in world
        .query::<(&WorldPosition, hecs::Or<&Body, &Craft>)>()
        .iter()
    {
        // A docked craft shows as part of its host
        if world.get::<&Docking>(entity).is_ok() {
            continue;
        }
        // where's this guy at on the screen
        let Some(at) = rig.world_to_screen(world_pos.pos, app) else {
            continue;
        };
        // is this guy blocked by someone else?
        if is_occluded(world, rig.world_pos(), entity, world_pos.pos) {
            continue;
        }
        let radius = world
            .get::<&SceneObject>(entity)
            // craft are too tiny to render properly
            .map_or(0.0, |object| object.scale as f64);
        let size = rig.apparent_radius_px(radius, world_pos.pos, app);
        shown.push(Shown {
            entity,
            at,
            size,
            look: look(marker_kind(world, entity), orbits.contains(&entity), size),
        });
    }
    let by_entity: HashMap<Entity, (Vec2, Look)> =
        shown.iter().map(|s| (s.entity, (s.at, s.look))).collect();

    shown.retain(|s| {
        let parent = world
            .get::<&ParentBody>(s.entity)
            .ok()
            .and_then(|parent| by_entity.get(&parent.id));
        // The selected thing shows even when it sits on its parent
        selected == Some(s.entity) || !covered_by_parent(s.at, parent)
    });
    shown
}

/// get which body is actually focused given what's selected
pub fn focus_body(world: &World, selected: Entity) -> Option<Entity> {
    let target = camera_target(world, selected);
    if world.get::<&Body>(target).is_ok() {
        Some(target)
    } else {
        world
            .get::<&ParentBody>(target)
            .ok()
            .map(|parent| parent.id)
    }
}

/// rank the labels by precedent, so that we can show the importanter ones
fn label_rank(
    world: &World,
    entity: Entity,
    selected: Option<Entity>,
    hovered: Option<Entity>,
    focus: Option<Entity>,
) -> Option<u8> {
    let in_focus = world
        .get::<&ParentBody>(entity)
        .is_ok_and(|parent| Some(parent.id) == focus);

    if Some(entity) == selected {
        Some(0)
    } else if Some(entity) == hovered {
        Some(1)
    } else if in_focus && marker_kind(world, entity) != Some(MarkerKind::Body) {
        Some(2)
    } else if in_focus {
        Some(3)
    } else {
        None
    }
}

fn place_labels(
    world: &World,
    shown: &[Shown],
    selected: Option<Entity>,
    hovered: Option<Entity>,
    app: &App,
) -> Vec<MapLabel> {
    let font = app
        .renderer
        .get_font_id_from_name("font")
        .expect("font is loaded at app startup");
    let focus = selected.and_then(|selected| focus_body(world, selected));

    // get all the things shown, and their labels
    let mut ranked: Vec<(u8, &Shown)> = shown
        .iter()
        .filter(|s| s.look != Look::Model) // don't show labels for close-enough bodies
        .filter_map(|s| Some((label_rank(world, s.entity, selected, hovered, focus)?, s)))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);

    let labels: Vec<MapLabel> = ranked
        .into_iter()
        .map(|(rank, s)| {
            let text = world
                .get::<&Named>(s.entity)
                .expect("bodies and crafts have names")
                .name
                .clone();
            let text_size = app.renderer.measure_text_in(font, &text);
            let radius = s.look.shape(false).map_or(0.0, |(_, _, radius, _)| radius);
            MapLabel {
                rect: Rectangle {
                    pos: s.at + vec2(radius + LABEL_GAP, -text_size.y * 0.5),
                    size: text_size,
                },
                text,
                color: if rank <= 1 {
                    // a craft
                    STYLE.text
                } else {
                    // a body
                    STYLE.text_secondary
                },
            }
        })
        .collect();

    let rects: Vec<Rectangle> = labels.iter().map(|label| label.rect).collect();
    labels
        .into_iter()
        .zip(keep_clear(&rects))
        .filter_map(|(label, keep)| keep.then_some(label))
        .collect()
}

fn keep_clear(rects: &[Rectangle]) -> Vec<bool> {
    let mut kept: Vec<Rectangle> = vec![];
    rects
        .iter()
        .map(|rect| {
            let clear = kept.iter().all(|k| !overlaps(k, rect));
            if clear {
                kept.push(*rect);
            }
            clear
        })
        .collect()
}

fn overlaps(a: &Rectangle, b: &Rectangle) -> bool {
    let shared = a.intersect(b);
    shared.size.x > 0.0 && shared.size.y > 0.0
}

#[cfg(test)]
mod tests {
    use nalgebra_glm::vec3;

    use super::*;

    fn craft() -> Craft {
        Craft {
            dry_mass: 1000.0,
            isp: None,
            command: None,
            command_scheduled: false,
            line_path_entity: None,
        }
    }

    #[test]
    fn a_craft_gets_its_marker_from_what_it_is() {
        let mut world = World::new();
        let station = world.spawn((
            craft(),
            Station {
                num_crew: 2,
                emergencies: vec![],
            },
        ));
        let flying = world.spawn((craft(),));
        let docked = world.spawn((
            craft(),
            Docking {
                host: station,
                host_port: 0,
                own_port: 0,
            },
        ));
        let orbit_line = world.spawn((WorldPosition {
            pos: vec3(0.0, 0.0, 0.0),
        },));

        assert_eq!(marker_kind(&world, station), Some(MarkerKind::Station));
        assert_eq!(marker_kind(&world, flying), Some(MarkerKind::Craft));
        assert_eq!(marker_kind(&world, docked), None);
        assert_eq!(marker_kind(&world, orbit_line), None);
    }

    #[test]
    fn a_small_thing_is_a_marker_only_while_its_orbit_shows() {
        let craft = Some(MarkerKind::Craft);
        assert_eq!(look(craft, true, 0.5), Look::Marker(MarkerKind::Craft));
        assert_eq!(look(craft, false, 0.5), Look::Dot);
        assert_eq!(look(None, false, 0.5), Look::Dot);
    }

    #[test]
    fn a_thing_big_enough_to_see_shows_as_its_model() {
        assert_eq!(
            look(Some(MarkerKind::Body), true, MARKER_RADIUS + 1.0),
            Look::Model
        );
        // With no orbit in view, a thing a few pixels across needs no dot
        assert_eq!(look(Some(MarkerKind::Body), false, 3.0), Look::Model);
    }

    #[test]
    fn a_thing_hides_under_the_marker_of_its_parent_but_not_under_a_dot() {
        let at = vec2(100.0, 100.0);
        let near = vec2(104.0, 100.0);
        let far = vec2(200.0, 100.0);
        let marker = Look::Marker(MarkerKind::Body);
        assert!(covered_by_parent(at, Some(&(near, marker))));
        assert!(!covered_by_parent(at, Some(&(near, Look::Dot))));
        assert!(!covered_by_parent(at, Some(&(far, marker))));
        assert!(!covered_by_parent(at, None));
    }
}
