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
use nalgebra_glm::{vec2, Vec4};

use crate::{
    astro::{
        epoch::EphemerisTime,
        units::{KM_PER_EARTH_RADIUS, SECONDS_PER_DAY},
    },
    hud::{
        format, header_label, key_label,
        panel::{CommandMessages, PanelCtx},
        sensor_view::SensorView,
        set_if_changed, stat_row, Binding, Section,
    },
    sim::{
        bodies::Body,
        docking::{dock_tree, free_ports, Docking, PortHost},
        hierarchy::{Named, ParentBody},
        industry::{factory_power_factor, Factory},
        propulsion::Craft,
        resources::{
            power_factor, resource_store_amount, station_r_au, station_resource_amount_flow,
            Electrolyzer, Miner, Resource, ResourceStore, SolarPanel,
        },
        sensor::{sensor_pixels, tiles_seen, Sensor},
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

/// Holds what a switch row shows, for a binding to update
#[derive(Clone)]
struct Switch {
    enabled: Rc<Cell<bool>>,
    status: Rc<RefCell<String>>,
    color: Rc<Cell<Vec4>>,
}

impl Switch {
    fn new() -> Self {
        Self {
            enabled: Rc::new(Cell::new(false)),
            status: Rc::new(RefCell::new(String::new())),
            color: Rc::new(Cell::new(STYLE.text)),
        }
    }

    /// Show a module that uses `watts` when it runs at full power
    fn show(&self, enabled: bool, watts: f32, factor: f32, idle: Option<&str>) {
        let (status, color) = switch_status(enabled, watts, factor, idle);
        self.enabled.set(enabled);
        set_if_changed(&self.status, status);
        self.color.set(color)
    }
}

/// Get the text and color beside the toggle of a module, from its state and the power that its host can give
fn switch_status(enabled: bool, watts: f32, factor: f32, idle: Option<&str>) -> (String, Vec4) {
    if !enabled {
        // A module that is off shows what it uses when it is on
        (format::power(-watts), STYLE.text_disabled)
    } else if let Some(reason) = idle {
        (reason.into(), STYLE.warning)
    } else if factor <= 0.0 {
        ("no power".into(), STYLE.negative)
    } else if factor < 1.0 {
        (format!("{:.0}% power", factor * 100.0), STYLE.warning)
    } else {
        (format::power(-watts), STYLE.text)
    }
}

/// Get the alert color of a tank, or None if the tank does not need attention
fn tank_alert(amount: f32, rate: f32) -> Option<Vec4> {
    // Sets how early a tank that empties shows a warning
    const SOON_S: f32 = 30.0 * SECONDS_PER_DAY as f32;
    if rate >= 0.0 {
        None
    } else if amount <= 0.0 {
        Some(STYLE.negative)
    } else if amount / -rate < SOON_S {
        Some(STYLE.warning)
    } else {
        None
    }
}

fn switch_row(
    name: &str,
    switch: &Switch,
    msg: CommandMessages,
    ctx: &PanelCtx,
) -> Container<CommandMessages> {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    row(
        key_label(name, ctx.app),
        container![
            Label::new(switch.status.clone(), font, &ctx.app.renderer).color(switch.color.clone()),
            Toggle::new("", switch.enabled.clone(), font, &ctx.app.renderer).on_toggle(msg),
        ]
        .flow(Flow::Horizontal)
        .cross_align(Align::Center)
        .padding(vec2(0.0, 0.0)),
    )
}

pub fn module_list(ctx: &PanelCtx, station: Entity) -> Section {
    let mut out = Section::default();

    let total = ctx.world.get::<&PortHost>(station).unwrap().ports;
    let used = total - free_ports(&ctx.world, station);

    let number_docked = dock_tree(&ctx.world, station).len();

    if number_docked > 1 {
        out.push(
            Button::<CommandMessages>::text(vec2(WIDTH, 30.0), "Transfers")
                .on_click(CommandMessages::OpenTransfer { craft: station }),
        );
    }

    out.push(header_label(&format!("Ports {used}/{total}"), ctx.app));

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
    let text = Rc::new(RefCell::new(String::new()));

    let mut out = Section::default();
    out.push(stat_row(
        "Solar array",
        text.clone(),
        STYLE.text,
        WIDTH,
        ctx.app,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, _now: EphemerisTime| {
            let station = world.get::<&Docking>(module).unwrap().host;
            let r_au = station_r_au(world, station);
            let Ok(panel) = world.get::<&SolarPanel>(module) else {
                return;
            };
            set_if_changed(&text, format::power(panel.output_w(r_au)));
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
                    "empty".into()
                } else if rate < 0.0 {
                    format!("empty in {}", until(amount / -rate))
                } else if rate > 0.0 && amount < t.capacity {
                    format!("full in {}", until((t.capacity - amount) / rate))
                } else if rate > 0.0 {
                    "venting".into()
                } else if amount >= t.capacity {
                    "full".into()
                } else {
                    "stable".into()
                },
            );
        }));

    out
}

fn fabricator_section(ctx: &PanelCtx, module: Entity) -> Section {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let mut out = Section::default();

    let factory = ctx.world.get::<&Factory>(module).unwrap();
    let Some(job) = &factory.current_job else {
        out.push(row(
            key_label("Fabricator", ctx.app),
            Button::fit("Build...", font, &ctx.app.renderer, vec2(8.0, 4.0))
                .look(ButtonLook::accented(&STYLE))
                .on_click(CommandMessages::OpenFabricator {
                    fabricator_entity: module,
                }),
        ));
        return out;
    };
    let part_name = ctx.parts.get(job.part_id).unwrap().name.clone();

    let switch = Switch::new();
    let progress = Rc::new(Cell::new(0.0));
    let countdown = Rc::new(RefCell::new(String::new()));

    out.push(switch_row(
        "Fabricator",
        &switch,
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
                    Some(et) => format::countdown(et, now),
                    None => "stalled".into(),
                },
            );

            switch.show(factory.enabled, factory.power_watts, factor, None);
        }));

    out
}

fn electrolyzer_section(ctx: &PanelCtx, module: Entity) -> Section {
    let host = ctx
        .world
        .get::<&Docking>(module)
        .expect("modules dock to a host")
        .host;
    let switch = Switch::new();

    let mut out = Section::default();
    out.push(switch_row(
        "Electrolyzer",
        &switch,
        CommandMessages::ToggleElectrolyzer {
            electrolyzer_entity: module,
        },
        ctx,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, _now: EphemerisTime| {
            if let Ok(el) = world.get::<&Electrolyzer>(module) {
                let idle = (!el.is_running(world, host)).then_some("no water");
                switch.show(el.enabled, el.power_watts, power_factor(world, host), idle);
            }
        }));

    out
}

fn miner_section(ctx: &PanelCtx, module: Entity) -> Section {
    let host = ctx
        .world
        .get::<&Docking>(module)
        .expect("modules dock to a host")
        .host;
    let switch = Switch::new();

    let mut out = Section::default();
    out.push(switch_row(
        "Miner",
        &switch,
        CommandMessages::ToggleMiner {
            miner_entity: module,
        },
        ctx,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, _now: EphemerisTime| {
            if let Ok(miner) = world.get::<&Miner>(module) {
                let idle = (!miner.is_running(world, host)).then_some("not landed");
                switch.show(
                    miner.enabled,
                    miner.power_watts,
                    power_factor(world, host),
                    idle,
                );
            }
        }));

    out
}

fn sensor_section(ctx: &PanelCtx, module: Entity) -> Section {
    const VIEW_PIXELS: usize = 16;

    let instrument = ctx.world.get::<&Sensor>(module).unwrap().instrument;
    let host = ctx
        .world
        .get::<&Docking>(module)
        .expect("modules dock to a host")
        .host;
    let switch = Switch::new();
    let pixels = Rc::new(RefCell::new(vec![]));
    let coverage = Rc::new(RefCell::new(String::new()));

    let mut out = Section::default();
    out.push(switch_row(
        instrument.name(),
        &switch,
        CommandMessages::ToggleSensor {
            sensor_entity: module,
        },
        ctx,
    ));
    out.push(SensorView::new(pixels.clone(), VIEW_PIXELS, 128.0));
    out.push(stat_row(
        "Tiles seen",
        coverage.clone(),
        STYLE.text,
        WIDTH,
        ctx.app,
    ));

    out.bindings
        .push(Binding::new(move |world: &World, now: EphemerisTime| {
            let Ok(sensor) = world.get::<&Sensor>(module) else {
                return;
            };
            let view = sensor_pixels(world, module, now, VIEW_PIXELS);
            let seen = view
                .as_ref()
                .map(|(body, _)| tiles_seen(world, *body, sensor.instrument));
            let idle = match seen {
                None => Some("no orbit"),
                Some((_, 0)) => Some("no surface"),
                Some(_) => None,
            };
            switch.show(
                sensor.enabled,
                sensor.power_watts,
                power_factor(world, host),
                idle,
            );
            set_if_changed(
                &coverage,
                match seen {
                    Some((seen, total)) if total > 0 => format!("{seen} / {total}"),
                    _ => "-".into(),
                },
            );
            *pixels.borrow_mut() = view.map(|(_, pixels)| pixels).unwrap_or_default();
        }));

    out
}

fn docked_craft_section(ctx: &PanelCtx, host: Entity, guest: Entity, view: DockedView) -> Section {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let (header, other) = match view {
        DockedView::Guest => ("Docked", guest),
        DockedView::Host => ("Docked to", host),
    };
    let name = &ctx.world.get::<&Named>(other).unwrap().name;

    let mut out = Section::default();
    out.push(row(
        container![
            key_label(header, ctx.app),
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
                    Some(et) => format::countdown(et, now),
                    None => "stalled".into(),
                },
            };
            set_if_changed(&countdown, s);
        }
    }));

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_that_is_off_shows_its_rated_power_dimmed() {
        assert_eq!(
            switch_status(false, 5000.0, 1.0, None),
            ("-5.00 kW".into(), STYLE.text_disabled)
        );
    }

    #[test]
    fn a_module_that_cannot_run_says_why() {
        assert_eq!(
            switch_status(true, 5000.0, 1.0, Some("no water")),
            ("no water".into(), STYLE.warning)
        );
    }

    #[test]
    fn a_starved_module_shows_its_share_of_the_power() {
        assert_eq!(
            switch_status(true, 15.0, 0.4, None),
            ("40% power".into(), STYLE.warning)
        );
        assert_eq!(
            switch_status(true, 15.0, 0.0, None),
            ("no power".into(), STYLE.negative)
        );
    }

    #[test]
    fn a_running_module_shows_its_power() {
        assert_eq!(
            switch_status(true, 15.0, 1.0, None),
            ("-15 W".into(), STYLE.text)
        );
    }

    #[test]
    fn a_tank_that_empties_soon_shows_a_warning() {
        let day = SECONDS_PER_DAY as f32;
        assert_eq!(tank_alert(10.0 * day, -1.0), Some(STYLE.warning));
        assert_eq!(tank_alert(100.0 * day, -1.0), None);
    }

    #[test]
    fn an_empty_tank_that_something_needs_is_critical() {
        assert_eq!(tank_alert(0.0, -1.0), Some(STYLE.negative));
        assert_eq!(tank_alert(0.0, 0.0), None);
    }
}
