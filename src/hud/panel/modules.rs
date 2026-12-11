use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use apricot::{
    container,
    ui::{
        Align, Button, ButtonLook, Container, Flow, Justify, Label, ProgressBar, Toggle, Widget,
        STYLE,
    },
};
use hecs::{Entity, World};
use nalgebra_glm::vec2;

use crate::{
    astro::{epoch::EphemerisTime, units::KM_PER_EARTH_RADIUS},
    hud::{
        panel::{CommandMessages, PanelCtx},
        set_if_changed, stat_row, Binding, Section,
    },
    sim::{
        bodies::Body,
        docking::{dock_tree, free_ports, Docking, PortHost},
        hierarchy::{Named, ParentBody},
        industry::{factory_power_factor, Factory},
        propulsion::Craft,
        resources::{
            resource_store_amount, station_r_au, station_resource_amount_flow, Electrolyzer, Miner,
            Resource, ResourceStore, SolarPanel,
        },
        sensor::Sensor,
        world_position::WorldPosition,
    },
};

enum DockedView {
    /// Something is docked to one of our ports, view the guest
    Guest,
    /// We're docked to one of their ports, view the host
    Host,
}

const WIDTH: f32 = 280.0;
fn row(
    left: impl Widget<CommandMessages> + 'static,
    right: impl Widget<CommandMessages> + 'static,
) -> Container<CommandMessages> {
    container![left, right]
        .flow(Flow::Horizontal)
        .justify(Justify::SpaceBetween)
        .cross_align(Align::Center)
        .fixed_width(WIDTH)
        .padding(vec2(0.0, 0.0))
}

fn switch_row(
    name: &str,
    power: &Rc<RefCell<String>>,
    enabled: &Rc<Cell<bool>>,
    msg: CommandMessages,
    ctx: &PanelCtx,
) -> Container<CommandMessages> {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    row(
        Label::new(name, font_small_bold, &ctx.app.renderer).color(STYLE.text_secondary),
        container![
            Label::new(power.clone(), font, &ctx.app.renderer),
            Toggle::new("", enabled.clone(), font, &ctx.app.renderer).on_toggle(msg),
        ]
        .flow(Flow::Horizontal)
        .cross_align(Align::Center)
        .padding(vec2(0.0, 0.0)),
    )
}

pub fn module_list(ctx: &PanelCtx, station: Entity) -> Section {
    let mut out = Section::default();

    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();

    let total = ctx.world.get::<&PortHost>(station).unwrap().ports;
    let used = total - free_ports(&ctx.world, station);

    let number_docked = dock_tree(&ctx.world, station).len();

    if number_docked > 1 {
        out.push(
            Button::<CommandMessages>::text(vec2(WIDTH, 30.0), "Transfers")
                .on_click(CommandMessages::OpenTransfer { craft: station }),
        );
    }

    out.push(Label::new(
        format!("PORTS ({used}/{total})"),
        font_small_bold,
        &ctx.app.renderer,
    ));

    for i in 0..total {
        out.merge(module_section(ctx, station, i).into_group());
    }

    out
}

fn module_section(ctx: &PanelCtx, host: Entity, i: u32) -> Section {
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let font_small_italic = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-italic")
        .unwrap();

    let mut out = Section::default();

    if let Some(module) = ctx
        .world
        .query::<&Docking>()
        .iter()
        .find(|(_, docking)| docking.host == host && docking.host_port == i)
        .map(|(e, _)| e)
    {
        if ctx.world.get::<&SolarPanel>(module).is_ok() {
            out.merge(solar_panel_section(ctx, module));
        } else if ctx.world.get::<&ResourceStore>(module).is_ok() {
            out.merge(resource_store_section(ctx, module));
        } else if ctx.world.get::<&Factory>(module).is_ok() {
            out.merge(fabricator_section(ctx, module));
        } else if ctx.world.get::<&Electrolyzer>(module).is_ok() {
            out.merge(electrolyzer_section(ctx, module));
        } else if ctx.world.get::<&Miner>(module).is_ok() {
            out.merge(miner_section(ctx, module));
        } else if ctx.world.get::<&Sensor>(module).is_ok() {
            out.merge(sensor_section(ctx, module));
        } else if ctx.world.get::<&Craft>(module).is_ok() {
            out.merge(docked_craft_section(ctx, host, module, DockedView::Guest));
        } else {
            out.push(Label::new(
                "Unknown module!!!",
                font_small_bold,
                &ctx.app.renderer,
            ));
        }
    } else if let Some(docking) = ctx
        .world
        .get::<&Docking>(host)
        .ok()
        .filter(|docking| docking.own_port == i)
    {
        out.merge(docked_craft_section(
            ctx,
            docking.host,
            host,
            DockedView::Host,
        ));
    } else if let Some((fab, part_id)) =
        ctx.world
            .query::<(&Docking, &Factory)>()
            .iter()
            .find_map(|(e, (d, f))| {
                if d.host != host || f.reserved_port != Some(i) {
                    return None;
                }
                let part_id = f.current_job.as_ref().map(|j| j.part_id)?;
                Some((e, part_id))
            })
    {
        out.merge(reserved_port_section(ctx, fab, part_id));
    } else {
        out.push(Label::new(
            "Available",
            font_small_italic,
            &ctx.app.renderer,
        ));
    }

    out
}

fn solar_panel_section(ctx: &PanelCtx, module: Entity) -> Section {
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let text = Rc::new(RefCell::new(String::new()));

    let mut out = Section::default();
    out.push(stat_row(
        "Solar array",
        text.clone(),
        STYLE.text,
        WIDTH,
        ctx.app,
    ));

    out.bindings.push(Binding::new({
        let text = text.clone();
        let last = Cell::new(f32::NAN);
        move |world: &World, _now: EphemerisTime| {
            let station = world.get::<&Docking>(module).unwrap().host;
            let r_au = station_r_au(world, station);
            let Ok(panel) = world.get::<&SolarPanel>(module) else {
                return;
            };
            let kw = panel.output_w(r_au) * Resource::Energy.presentation_scalars().1;
            if kw != last.get() {
                last.set(kw);
                *text.borrow_mut() = format!("{kw:+.2} kW")
            }
        }
    }));

    out
}

fn resource_store_section(ctx: &PanelCtx, module: Entity) -> Section {
    let tank = ctx.world.get::<&ResourceStore>(module).unwrap();
    let status = Rc::new(RefCell::new(String::new()));
    let fill = Rc::new(Cell::new(0.0));

    let mut out = Section::default();
    out.push(stat_row(
        tank.resource.long_name(),
        status.clone(),
        STYLE.text,
        WIDTH,
        ctx.app,
    ));
    out.push(ProgressBar::new(vec2(WIDTH, 4.0)).progress(fill.clone()));

    out.bindings
        .push(Binding::new(move |world: &World, now: EphemerisTime| {
            let station = world.get::<&Docking>(module).unwrap().host;
            let Ok(t) = world.get::<&ResourceStore>(module) else {
                return;
            };
            let amount = resource_store_amount(world, module, now);
            let rate = station_resource_amount_flow(world, station, t.resource);
            let until = |secs: f32| EphemerisTime::from_secs(secs as f64).short_duration();

            fill.set(amount / t.capacity);
            set_if_changed(
                &status,
                if amount == 0.0 {
                    "Empty".into()
                } else if rate < 0.0 {
                    format!("empty in {}", until(amount / -rate))
                } else if rate > 0.0 && amount < t.capacity {
                    format!("full in {}", until((t.capacity - amount) / rate))
                } else if rate > 0.0 {
                    "Venting".into()
                } else if amount >= t.capacity {
                    "Full".into()
                } else {
                    "Stable".into()
                },
            );
        }));

    out
}

fn fabricator_section(ctx: &PanelCtx, module: Entity) -> Section {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let mut out = Section::default();

    let factory = ctx.world.get::<&Factory>(module).unwrap();
    let Some(job) = &factory.current_job else {
        out.push(row(
            Label::new("Fabricator", font_small_bold, &ctx.app.renderer)
                .color(STYLE.text_secondary),
            Button::fit("Build...", font, &ctx.app.renderer, vec2(8.0, 4.0))
                .look(ButtonLook::accented(&STYLE))
                .on_click(CommandMessages::OpenFabricator {
                    fabricator_entity: module,
                }),
        ));
        return out;
    };
    let part_name = ctx.parts.get(job.part_id).unwrap().name.clone();

    let power = Rc::new(RefCell::new(String::new()));
    let enabled = Rc::new(Cell::new(true));
    let progress = Rc::new(Cell::new(0.0));
    let countdown = Rc::new(RefCell::new(String::new()));

    out.push(switch_row(
        "Fabricator",
        &power,
        &enabled,
        CommandMessages::ToggleFabricator {
            fabricator_entity: module,
        },
        ctx,
    ));
    out.push(row(
        Label::new(part_name, font, &ctx.app.renderer),
        Label::new(countdown.clone(), font, &ctx.app.renderer),
    ));
    let cancel = Button::fit("Cancel", font, &ctx.app.renderer, vec2(0.0, 0.0))
        .look(ButtonLook::link(&STYLE))
        .on_click(CommandMessages::CancelFabricator {
            fabricator_entity: module,
        });
    let bar_width = WIDTH - cancel.measure().x - 8.0;
    out.push(row(
        ProgressBar::new(vec2(bar_width, 4.0)).progress(progress.clone()),
        cancel,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, now: EphemerisTime| {
            let factor = factory_power_factor(world, module);
            let factory = world.get::<&Factory>(module).unwrap();
            let job = factory
                .current_job
                .as_ref()
                .expect("the panel rebuilds as soon as a job ends");

            progress.set(job.progress(&factory, factor, now) as f32);
            set_if_changed(
                &countdown,
                match job.completion_et(&factory, factor, now) {
                    Some(et) if now >= et => "Done".into(),
                    Some(et) => (et - now).short_duration(),
                    None => "Stalled".into(),
                },
            );

            enabled.set(factory.enabled);
            let kw = if factory.enabled {
                -factory.power_watts
            } else {
                0.0
            } * Resource::Energy.presentation_scalars().1;
            set_if_changed(&power, format!("{kw:.2} kW"));
        }));

    out
}

fn electrolyzer_section(ctx: &PanelCtx, module: Entity) -> Section {
    let power = Rc::new(RefCell::new(String::new()));
    let enabled = Rc::new(Cell::new(false));

    let mut out = Section::default();
    out.push(switch_row(
        "Electrolyzer",
        &power,
        &enabled,
        CommandMessages::ToggleElectrolyzer {
            electrolyzer_entity: module,
        },
        ctx,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, _now: EphemerisTime| {
            if let Ok(el) = world.get::<&Electrolyzer>(module) {
                enabled.set(el.enabled);
                let kw = if el.enabled { -el.power_watts } else { 0.0 }
                    * Resource::Energy.presentation_scalars().1;
                set_if_changed(&power, format!("{kw:.2} kW"));
            }
        }));

    out
}

fn miner_section(ctx: &PanelCtx, module: Entity) -> Section {
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();

    let mut out = Section::default();

    let text = Rc::new(RefCell::new(String::new()));
    let enabled = Rc::new(Cell::new(false));

    out.push(Label::new("MINER", font_small_bold, &ctx.app.renderer));
    out.push(
        Toggle::new("Enabled:", enabled.clone(), font, &ctx.app.renderer).on_toggle(
            CommandMessages::ToggleMiner {
                miner_entity: module,
            },
        ),
    );
    out.push(Label::new(text.clone(), font, &ctx.app.renderer));

    out.bindings.push(Binding::new({
        let text = text.clone();
        let enabled = enabled.clone();
        move |world: &World, _now: EphemerisTime| {
            if let Ok(miner) = world.get::<&Miner>(module) {
                enabled.set(miner.enabled);
                let kw = if miner.enabled {
                    -miner.power_watts
                } else {
                    0.0
                } * Resource::Energy.presentation_scalars().1;
                *text.borrow_mut() = format!("Power draw: {kw:-.2} kW")
            }
        }
    }));

    out
}

fn sensor_section(ctx: &PanelCtx, module: Entity) -> Section {
    let instrument = ctx.world.get::<&Sensor>(module).unwrap().instrument;
    let power = Rc::new(RefCell::new(String::new()));
    let enabled = Rc::new(Cell::new(false));
    let range = Rc::new(RefCell::new(String::new()));
    let resolution = Rc::new(RefCell::new(String::new()));

    let mut out = Section::default();
    out.push(switch_row(
        instrument.name(),
        &power,
        &enabled,
        CommandMessages::ToggleSensor {
            sensor_entity: module,
        },
        ctx,
    ));
    out.push(stat_row("Range", range.clone(), STYLE.text, WIDTH, ctx.app));
    out.push(stat_row(
        "Resolution",
        resolution.clone(),
        STYLE.text,
        WIDTH,
        ctx.app,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, _now: EphemerisTime| {
            let Ok(sensor) = world.get::<&Sensor>(module) else {
                return;
            };
            enabled.set(sensor.enabled);
            let kw = if sensor.enabled {
                -sensor.power_watts
            } else {
                0.0
            } * Resource::Energy.presentation_scalars().1;
            set_if_changed(&power, format!("{kw:.2} kW"));

            let craft = world
                .get::<&Docking>(module)
                .expect("modules are docked to a craft")
                .host;
            let parent = world
                .get::<&ParentBody>(craft)
                .expect("crafts have a parent body")
                .id;
            let craft_pos = world
                .get::<&WorldPosition>(craft)
                .expect("crafts have a world position")
                .pos;
            let body_pos = world
                .get::<&WorldPosition>(parent)
                .expect("bodies have a world position")
                .pos;
            let radius = world
                .get::<&Body>(parent)
                .expect("parents are bodies")
                .body_radius;

            let distance = (craft_pos - body_pos).norm();
            let km = |er: f64| format!("{:.0} km", er * KM_PER_EARTH_RADIUS);
            set_if_changed(&range, km(distance - radius));
            set_if_changed(&resolution, km(sensor.footprint_width(distance, radius)));
        }));

    out
}

fn docked_craft_section(ctx: &PanelCtx, host: Entity, guest: Entity, view: DockedView) -> Section {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let (header, other) = match view {
        DockedView::Guest => ("Docked", guest),
        DockedView::Host => ("Docked to", host),
    };
    let name = &ctx.world.get::<&Named>(other).unwrap().name;

    let mut out = Section::default();
    out.push(row(
        container![
            Label::new(header, font_small_bold, &ctx.app.renderer).color(STYLE.text_secondary),
            Button::fit(name, font, &ctx.app.renderer, vec2(0.0, 0.0))
                .look(ButtonLook::link(&STYLE))
                .on_click(CommandMessages::SelectEntity { entity: other }),
        ]
        .flow(Flow::Horizontal)
        .cross_align(Align::Center)
        .padding(vec2(0.0, 0.0)),
        Button::fit("Undock", font, &ctx.app.renderer, vec2(8.0, 4.0))
            .on_click(CommandMessages::Undock { entity: guest }),
    ));
    out
}

fn reserved_port_section(ctx: &PanelCtx, fab: Entity, part_id: u64) -> Section {
    let font_small_bold = ctx
        .app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();

    let mut out = Section::default();
    let name = ctx.parts.get(part_id).map_or("???", |d| d.name.as_str());

    let countdown = Rc::new(RefCell::new(String::new()));

    out.push(row(
        Label::new(format!("Reserved for {name}"), font, &ctx.app.renderer)
            .color(STYLE.text_secondary),
        Label::new(countdown.clone(), font, &ctx.app.renderer),
    ));

    out.bindings.push(Binding::new({
        move |world: &World, now: EphemerisTime| {
            let factor = factory_power_factor(world, fab);
            let Ok(factory) = world.get::<&Factory>(fab) else {
                return;
            };
            let s = match factory.current_job.as_ref() {
                None => String::new(),
                Some(job) => match job.completion_et(&factory, factor, now) {
                    Some(et) if now >= et => String::from("DONE"),
                    Some(et) => format!("T- {}", (et - now).short_duration()),
                    None => String::from("T-"),
                },
            };
            if *countdown.borrow() != s {
                *countdown.borrow_mut() = s;
            }
        }
    }));

    out
}
