use apricot::ui::{Button, ButtonLook, Label, STYLE};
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
        atmosphere::{Atmosphere, Gas},
        bodies::{Body, Dipole},
        classifier::Survey,
        hierarchy::{Named, ParentBody},
        parts::PartInventory,
        propulsion::Craft,
        sensor::{BodyProperty, KnownProperties},
    },
};
pub fn body_selection(ctx: &PanelCtx, selected: Entity) -> Section {
    const WIDTH: f32 = 280.0;
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();

    let body = ctx.world.get::<&Body>(selected).unwrap();
    let inventory = ctx.world.get::<&PartInventory>(selected).unwrap();

    let mut out = Section::default();

    let known = ctx
        .world
        .get::<&KnownProperties>(selected)
        .expect("every body has KnownProperties");

    let core = if known.knows(BodyProperty::CoreMass) {
        format!("{:.0}%", 100.0 * body.core_share())
    } else {
        "-".into()
    };

    let field = if known.knows(BodyProperty::MagneticField) {
        body.magnetic_field.map_or("none".into(), field_row)
    } else {
        "-".into()
    };

    let known_air = ctx.world.get::<&Survey>(selected).ok();
    let (air, pressure, temperature) = match known_air.as_deref() {
        Some(known) if known.read => air_rows(known),
        _ => ("-".into(), "-".into(), "-".into()),
    };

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

    let mut physical = Section::default();
    physical.push(header_label("Body", ctx.app));
    for (k, v) in [
        // TODO: Support earth symbol and exponents in apricot's font cache
        ("Radius", format!("{:.1} ER", body.body_radius)),
        ("Mass", format!("{:.3} EM", body.mass())),
        ("Density", format!("{:.1} g/cm^3", body.density)),
        ("Day length", format!("{:.1} h", body.rotation_period_hours)),
        ("Air", air),
        ("Pressure", pressure),
        ("Temperature", temperature),
        ("Core mass", core),
        ("Magnetic field", field),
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

fn air_rows(known: &Survey) -> (String, String, String) {
    let (low, high) = known.likely_range();
    let pressure = match (low.air, high.air) {
        (None, None) => "none".to_string(),
        (None, Some(_)) => format!("< {} bar", figures(high.pressure)),
        _ if low.pressure == high.pressure => format!("{} bar", figures(low.pressure)),
        _ => format!("{}-{} bar", figures(low.pressure), figures(high.pressure)),
    };
    let temperature = if high.temperature - low.temperature < 1.0 {
        format!("{:.0} K", low.temperature)
    } else {
        format!("{:.0}-{:.0} K", low.temperature, high.temperature)
    };
    let air = known
        .likeliest()
        .air
        .map_or("none".to_string(), |air| gases(&air));
    (air, pressure, temperature)
}

/// Gives the strength of a field at the equator, in uT, and how far it leans from the spin axis
fn field_row(dipole: Dipole) -> String {
    format!(
        "{} uT, {:.0} deg tilt",
        figures(dipole.surface_tesla * 1e6),
        dipole.tilt.to_degrees()
    )
}

fn figures(value: f64) -> String {
    let decimals = (1 - value.log10().floor() as i32).max(0) as usize;
    format!("{value:.decimals$}")
}

fn gases(air: &Atmosphere) -> String {
    let mut gases: Vec<Gas> = Gas::ALL
        .into_iter()
        .filter(|&gas| air.fraction(gas) >= 0.001)
        .collect();
    gases.sort_by(|a, b| air.fraction(*b).total_cmp(&air.fraction(*a)));
    gases
        .iter()
        .map(|gas| gas.symbol())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressures_show_two_figures_that_count() {
        assert_eq!(figures(0.0063), "0.0063");
        assert_eq!(figures(0.25), "0.25");
        assert_eq!(figures(1.58), "1.6");
    }
}
