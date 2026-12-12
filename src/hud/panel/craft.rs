use std::{cell::RefCell, rc::Rc};

use apricot::ui::{Button, ButtonLook, Container, Flow, Justify, Label, Rule, STYLE};
use hecs::{Entity, World};
use nalgebra_glm::{vec2, Vec2};

use crate::{
    astro::epoch::EphemerisTime,
    hud::{
        format, header_label,
        panel::{CommandMessages, PanelCtx},
        set_if_changed, stat_row, Binding, Section,
    },
    sim::{
        docking::Docking,
        hierarchy::Named,
        mission::ScheduledBurn,
        propulsion::{craft_dv, Craft},
    },
};

pub fn craft_selection(ctx: &PanelCtx, selected: Entity) -> Section {
    let mut out = Section::default();

    const WIDTH: f32 = 280.0;

    let craft_dv_text = Rc::new(RefCell::new(String::new()));

    if let Ok(_) = ctx.world.get::<&Docking>(selected) {
        out.push(
            Button::<CommandMessages>::text(vec2(WIDTH, 30.0), "Undock")
                .on_click(CommandMessages::Undock { entity: selected }),
        );
    } else {
        out.merge(mission_section(ctx, selected));
    }
    out.push(header_label("Engine", ctx.app));
    out.push(stat_row(
        "Delta-v",
        craft_dv_text.clone(),
        STYLE.text,
        WIDTH,
        ctx.app,
    ));

    out.bindings.push(Binding::new({
        let craft_dv_text = craft_dv_text.clone();
        move |world: &World, now: EphemerisTime| {
            set_if_changed(
                &craft_dv_text,
                format!("{:.0} m/s", craft_dv(world, selected, now)),
            );
        }
    }));

    out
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

    let is_idle = craft.command.is_none();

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
        let header = if craft.command_scheduled {
            title
        } else {
            format!("{title} (queued)")
        };
        out.push(Label::new(header, font, &ctx.app.renderer).color(STYLE.accent));

        for burn in command.burn_schedule() {
            out.merge(burn_card(ctx, &burn));
        }

        if !craft.command_scheduled {
            out.push(
                Button::<CommandMessages>::text(vec2(WIDTH, 30.0), "Cancel Mission")
                    .on_click(CommandMessages::CancelCommand { craft: selected }),
            );
        }
    } else {
        out.push(
            Label::new("No mission", font_small_italic, &ctx.app.renderer)
                .color(STYLE.text_disabled),
        );
    }

    if is_idle {
        out.push(
            Button::<CommandMessages>::text(vec2(WIDTH, 30.0), "Plan Mission...")
                .look(ButtonLook::accented(&STYLE))
                .on_click(CommandMessages::OpenManeuver { craft: selected }),
        )
    };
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
