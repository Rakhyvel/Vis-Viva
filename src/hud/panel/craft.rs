use std::{cell::RefCell, rc::Rc};

use apricot::{
    container,
    ui::{Align, Button, ButtonLook, Container, Flow, Justify, Label, Rule, STYLE},
};
use hecs::Entity;
use nalgebra_glm::{vec2, Vec2};

use crate::{
    astro::epoch::EphemerisTime,
    hud::{
        format, header_label,
        panel::{CommandMessages, PanelCtx},
        primary_button, set_if_changed, Binding, Section,
    },
    sim::{docking::Docking, hierarchy::Named, mission::ScheduledBurn, propulsion::Craft},
};

pub fn craft_selection(ctx: &PanelCtx, selected: Entity) -> Section {
    mission_section(ctx, selected)
}

/// Gives the main action of a craft, if it has one
fn primary_action(
    craft: Entity,
    docked: bool,
    idle: bool,
) -> Option<(&'static str, CommandMessages)> {
    match (idle, docked) {
        (false, _) => None,
        // A docked craft has to leave its host before it can fly a mission
        (true, true) => Some(("Undock", CommandMessages::Undock { entity: craft })),
        (true, false) => Some(("Plan mission", CommandMessages::OpenManeuver { craft })),
    }
}

fn mission_section(ctx: &PanelCtx, selected: Entity) -> Section {
    let mut out = Section::default();

    const WIDTH: f32 = 280.0;
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let font_small_italic = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-italic")
        .unwrap();

    let craft = ctx.world.get::<&Craft>(selected).unwrap();
    let docked = ctx.world.get::<&Docking>(selected).is_ok();

    out.push(header_label("Mission", ctx.app));

    if let Some(command) = &craft.command {
        let (verb, target) = command.title_parts();
        let name = ctx
            .world
            .get::<&Named>(target)
            .ok()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "???".into());
        let title = format!("{verb} {name}");

        if craft.command_scheduled {
            out.push(Label::new(title, font, &ctx.app.renderer));
        } else {
            // A queued mission can still be called off, so a small link sits beside it
            out.push(
                container![
                    Label::new(format!("{title} (queued)"), font, &ctx.app.renderer),
                    Button::fit("Cancel", font, &ctx.app.renderer, vec2(0.0, 0.0))
                        .look(ButtonLook::link(&STYLE))
                        .on_click(CommandMessages::CancelCommand { craft: selected }),
                ]
                .flow(Flow::Horizontal)
                .justify(Justify::SpaceBetween)
                .cross_align(Align::Center)
                .fixed_width(WIDTH)
                .padding(vec2(0.0, 0.0)),
            );
        }

        for burn in command.burn_schedule() {
            out.merge(burn_card(ctx, &burn));
        }
    } else {
        out.push(
            Label::new("No mission", font_small_italic, &ctx.app.renderer)
                .color(STYLE.text_disabled),
        );
    }

    if let Some((text, msg)) = primary_action(selected, docked, craft.command.is_none()) {
        out.push(primary_button(text, msg, ctx.app));
    }
    out.push(Rule::horizontal(WIDTH));

    out
}

fn burn_card(ctx: &PanelCtx, burn: &ScheduledBurn) -> Section {
    const WIDTH: f32 = 280.0;
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();

    let now = ctx.now;
    let done = now >= burn.t();
    let (title_color, date_color) = if done {
        (STYLE.positive, STYLE.positive)
    } else {
        (STYLE.text, STYLE.text_secondary)
    };

    let countdown = Rc::new(RefCell::new(String::new()));

    let mut out = Section::default();
    out.push(
        Container::new(vec![
            Box::new(
                Container::new(vec![
                    Box::new(
                        Label::new(burn.desc, font_small_bold, &ctx.app.renderer)
                            .color(title_color),
                    ),
                    Box::new(
                        Label::new(
                            format!("{:.0} m/s", burn.dv),
                            font_small_bold,
                            &ctx.app.renderer,
                        )
                        .color(title_color),
                    ),
                ])
                .flow(Flow::Horizontal)
                .justify(Justify::SpaceBetween)
                .padding(Vec2::zeros())
                .fixed_width(WIDTH - 16.0),
            ),
            Box::new(
                Label::new(
                    burn.t().as_calendar().unwrap_or("???".into()),
                    font,
                    &ctx.app.renderer,
                )
                .color(date_color),
            ),
            Box::new(Label::new(countdown.clone(), font, &ctx.app.renderer).color(date_color)),
        ])
        .border(STYLE.border, 1.0)
        .fixed_width(WIDTH)
        .padding(vec2(8.0, 8.0)),
    );

    out.bindings.push(Binding::new({
        let burn_t = burn.t();
        move |_world, now: EphemerisTime| {
            set_if_changed(&countdown, format::countdown(burn_t, now));
        }
    }));
    out
}
