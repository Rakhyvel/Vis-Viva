use apricot::ui::{Button, ButtonLook, Label, Rule, Widget, STYLE};
use hecs::Entity;
use nalgebra_glm::vec2;

use crate::{
    astro::{
        state::State,
        units::{EARTH_RADII_PER_AU, KM_PER_EARTH_RADIUS},
    },
    hud::{
        header_label,
        panel::{geology::geology_section, CommandMessages, PanelCtx},
        stat_row, Section,
    },
    sim::{
        bodies::Body,
        hierarchy::{Named, ParentBody},
        parts::PartInventory,
        propulsion::Craft,
    },
};
pub fn body_selection(ctx: &PanelCtx, selected: Entity) -> Section {
    const WIDTH: f32 = 280.0;
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();

    let body = ctx.world.get::<&Body>(selected).unwrap();
    let inventory = ctx.world.get::<&PartInventory>(selected).unwrap();

    let mut out = Section::default();

    if let Ok(parent) = ctx.world.get::<&ParentBody>(selected) {
        let state = ctx.world.get::<&State>(selected).unwrap();
        let parent_body = ctx.world.get::<&Body>(parent.id).unwrap();

        let orbits_star = ctx.world.get::<&ParentBody>(parent.id).is_err();
        let dist = |er: f64| {
            if orbits_star {
                format!("{:.2} AU", er / EARTH_RADII_PER_AU)
            } else {
                format!("{:.0} km", er * KM_PER_EARTH_RADIUS)
            }
        };

        let (apo, peri) = state.apsides(parent_body.mu);
        let ecc = state.ecc(parent_body.mu);
        let inc = state.inclination();

        let mut orbit = Section::default();
        orbit.push(header_label("Orbit", ctx.app));
        for (k, v) in [
            ("Apoapsis", apo.map_or("-".into(), dist)),
            ("Periapsis", dist(peri)),
            ("Eccentricity", format!("{:.3}", ecc)),
            ("Inclination", format!("{:.1} deg", inc.to_degrees())),
        ] {
            orbit.push(stat_row(k, v, STYLE.text, WIDTH, ctx.app));
        }
        out.merge(orbit.into_block());
    }

    // Know: name, radius, mass, density, orbital radius, rotation in hours
    // Have to find: atmos press, temp, core mass fraction, magnetic field
    let mut physical = Section::default();
    physical.push(header_label("Body", ctx.app));
    for (k, v) in [
        // TODO: Support earth symbol and exponents in apricot's font cache
        ("Radius", format!("{:.1} ER", body.body_radius)),
        ("Mass", format!("{:.3} EM", body.mass())),
        ("Density", format!("{:.1} g/cm^3", body.density)),
        ("Day length", format!("{:.1} h", body.rotation_period_hours)),
        // TODO: Replace the following with sensor estimates
        ("Pressure", String::from("-")),
        ("Temperature", String::from("-")),
        ("Core mass", String::from("-")),
        ("Magnetic field", String::from("-")),
    ] {
        physical.push(stat_row(k, v, STYLE.text, WIDTH, ctx.app));
    }
    for (part_id, quantity) in &inventory.parts {
        if *quantity > 0 {
            physical.push(Label::new(
                format!("{}: {}", part_id, quantity),
                font,
                &ctx.app.renderer,
            ));
        }
    }
    out.merge(physical.into_block());

    if body.tile_class().is_some() {
        out.merge(geology_section(ctx, selected).into_block());
    }

    let children: Vec<Entity> = ctx
        .world
        .query::<(&ParentBody, &Body)>()
        .iter()
        .filter(|(_, (p, _))| p.id == selected)
        .map(|(e, _)| e)
        .collect(); // TODO: We don't have to collect just to check for is_emtpy, do we?

    if !children.is_empty() {
        let has_parent = ctx.world.get::<&ParentBody>(selected).is_ok();
        let mut moons = Section::default();
        moons.push(header_label(
            if has_parent { "Moons" } else { "Planets" },
            ctx.app,
        ));
        for &child in &children {
            moons.push(entity_link(ctx, child));
        }
        out.merge(moons.into_block());
    }

    let craft: Vec<Entity> = ctx
        .world
        .query::<(&ParentBody, &Craft)>()
        .iter()
        .filter(|(_, (p, _))| p.id == selected)
        .map(|(e, _)| e)
        .collect(); // TODO: We don't have to collect just to check for is_emtpy, do we?

    if !craft.is_empty() {
        let mut list = Section::default();
        list.push(header_label("Craft", ctx.app));
        for &c in &craft {
            list.push(entity_link(ctx, c));
        }
        out.merge(list.into_block());
    }

    out
}

/// Makes a link that selects an entity by its name
fn entity_link(ctx: &PanelCtx, entity: Entity) -> Button<CommandMessages> {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let name = ctx
        .world
        .get::<&Named>(entity)
        .expect("bodies and crafts have names")
        .name
        .clone();
    Button::fit(name, font, &ctx.app.renderer, vec2(0.0, 0.0))
        .look(ButtonLook::link(&STYLE))
        .on_click(CommandMessages::SelectEntity { entity })
}
