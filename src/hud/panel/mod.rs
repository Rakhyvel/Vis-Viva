use apricot::{
    app::App,
    container,
    ui::{
        layout, Align, Anchor, AnchorPoint, Button, ButtonLook, Container, Flow, Label, Rule,
        ScrollContainer, Widget, STYLE,
    },
};
use hecs::{Entity, World};
use nalgebra_glm::{vec2, Vec2};

use crate::{
    astro::epoch::EphemerisTime,
    hud::{
        panel::{
            body::body_selection, craft::craft_selection, geology::GeologyView,
            modules::module_list,
        },
        Binding, Section, BLOCK_GAP,
    },
    sim::{
        bodies::Body,
        docking::PortHost,
        geomes::{Geome, Layer},
        hierarchy::{ancestor_chain, Named},
        industry::Factory,
        life_support::Station,
        parts::PartRegistry,
        propulsion::Craft,
    },
};

mod body;
mod craft;
pub mod geology;
mod modules;

#[derive(Clone)]
pub enum CommandMessages {
    OpenFabricator { fabricator_entity: Entity },
    CancelFabricator { fabricator_entity: Entity },
    ToggleFabricator { fabricator_entity: Entity },
    ToggleElectrolyzer { electrolyzer_entity: Entity },
    ToggleMiner { miner_entity: Entity },
    ToggleSensor { sensor_entity: Entity },
    ToggleGeology,
    ShowLayer { layer: Layer },
    Isolate { geome: Geome },
    CancelCommand { craft: Entity },
    Undock { entity: Entity },
    SelectEntity { entity: Entity },
    OpenManeuver { craft: Entity },
    OpenTransfer { craft: Entity },
}

/// Everything the panel builders read. Borrowed from Gameplay for the duration of one rebuild.
pub struct PanelCtx<'a> {
    pub app: &'a App,
    pub world: &'a World,
    pub parts: &'a PartRegistry,
    pub now: EphemerisTime,
    pub geology: &'a GeologyView,
}

pub fn build(
    ctx: &PanelCtx,
    selected: Option<Entity>,
    footer_h: f32,
) -> (Anchor<CommandMessages>, Vec<Binding>) {
    const WIDTH: f32 = 300.0;
    let panel_h = (ctx.app.window_size.y as f32 - footer_h + 1.0).max(0.0);

    let (header, section) = match selected {
        Some(selected) => (
            build_header(ctx, selected),
            build_selection_widgets(ctx, selected),
        ),
        None => (container![], Section::default()),
    };

    let divider = Rule::horizontal(WIDTH);
    let scroll_h =
        (panel_h - header.measure().y - <Rule as Widget<CommandMessages>>::measure(&divider).y)
            .max(0.0);

    let mut anchor = Anchor::new(
        container![
            header,
            divider,
            ScrollContainer::new(
                Vec2::new(WIDTH, scroll_h),
                Container::new(section.widgets)
                    .cross_align(Align::Start)
                    .gap(BLOCK_GAP),
            ),
        ]
        .padding(vec2(0.0, 0.0))
        .gap(0.0)
        .background_color(STYLE.surface)
        .border(STYLE.border, 1.0)
        .fixed_size(vec2(WIDTH, panel_h)),
        AnchorPoint::TopRight,
    );
    layout(ctx.app, &mut anchor);
    (anchor, section.bindings)
}

fn build_header(ctx: &PanelCtx, selected: Entity) -> Container<CommandMessages> {
    let font_big = ctx.app.renderer.get_font_id_from_name("font-big").unwrap();
    let name = ctx
        .world
        .get::<&Named>(selected)
        .map(|n| n.name.clone())
        .unwrap_or_else(|_| "???".into());

    container![
        Container::new(build_crumbs(ctx, selected))
            .flow(Flow::Horizontal)
            .cross_align(Align::Center)
            .padding(vec2(0.0, 0.0)),
        Label::new(name, font_big, &ctx.app.renderer)
    ]
    .cross_align(Align::Start)
}

fn build_selection_widgets(ctx: &PanelCtx, selected: Entity) -> Section {
    let mut out = Section::default();

    if ctx
        .world
        .entity(selected)
        .is_ok_and(|e| e.has::<Craft>() && !e.has::<Station>())
    {
        out.merge(craft_selection(ctx, selected));
    } else if ctx.world.get::<&Body>(selected).is_ok() {
        out.merge(body_selection(ctx, selected));
    }

    if ctx.world.get::<&PortHost>(selected).is_ok() {
        out.merge(module_list(ctx, selected));
    }

    out
}

fn build_crumbs(ctx: &PanelCtx, selected: Entity) -> Vec<Box<dyn Widget<CommandMessages>>> {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let ancestors = ancestor_chain(ctx.world, selected); // outermost first
    let mut crumbs: Vec<Box<dyn Widget<CommandMessages>>> = vec![];
    for (i, e) in ancestors.iter().enumerate() {
        if i > 0 {
            crumbs.push(Box::new(Label::new(">", font, &ctx.app.renderer)));
        }
        let name = ctx.world.get::<&Named>(*e).unwrap().name.clone();
        crumbs.push(Box::new(
            Button::fit(name, font, &ctx.app.renderer, vec2(0.0, 0.0))
                .look(ButtonLook::link(&STYLE))
                .on_click(CommandMessages::SelectEntity { entity: *e }),
        ));
    }
    crumbs.reverse();
    crumbs
}

pub fn panel_structure_bits(world: &World) -> u64 {
    let mut h = 0u64;
    for (e, f) in world.query::<&Factory>().iter() {
        let s = f.current_job.is_some() as u64;
        h ^= (e.id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ s;
    }
    for (e, c) in world.query::<&Craft>().iter() {
        let s = match (&c.command, c.command_scheduled) {
            (Some(_), true) => 2,
            (Some(_), false) => 1,
            _ => 0,
        };
        h ^= (e.id() as u64).wrapping_mul(0x1656_67B1_9E37_79F9) ^ s;
    }
    h
}
