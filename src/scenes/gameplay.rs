//! This module is responsible for defining the gameplay scene.

use apricot::{
    app::{App, Scene, SceneCommand},
    container,
    error::Error,
    model_set::ModelSet,
    ui::{recv_msgs, Anchor, AnchorPoint, Widget},
};
use hecs::Entity;
use sdl2::keyboard::Scancode;

use crate::{
    astro::state::State,
    generation::new_game::{new_game, NewGame},
    hud::{
        emergency::{emergency_lines, EmergencyBanner},
        fabricator::{FabricatorAction, FabricatorUi},
        footer::{Footer, FooterView, TurnMessages},
        game_over::GameOverUi,
        maneuver::ManeuverModal,
        panel::{self, geology::GeologyView, panel_structure_bits, CommandMessages, PanelCtx},
        timeline::{self, dock_failure_mark},
        transfer::{TransferResult, TransferUi},
        Binding,
    },
    render::{
        air::AirShells,
        assets::load_assets,
        camera::{camera_target, focus_point, framing_distance, BodyScale, CameraRig},
        exposure::Exposure,
        geology::GeologyTarget,
        markers::{focus_body, Markers},
        orbit_lines::{redraw_orbit, replace_line_path, spawn_body_orbit_line, style_orbit_lines},
        picking::Picker,
        scene::{attach_body_model, SceneRenderer},
    },
    scenes::selection::SelectionState,
    sim::{
        bodies::{Body, TileMap},
        docking::PortHost,
        geomes::{Geome, Layer},
        hierarchy::{Named, ParentBody},
        life_support::Station,
        parts::PartRegistry,
        Sim, SimEffect,
    },
};

/// Struct that contains info about the game state
pub struct Gameplay {
    sim: Sim,

    selection: SelectionState,

    rig: CameraRig,
    scene: SceneRenderer,
    picker: Picker,
    markers: Markers,
    body_scale: BodyScale,

    exposure: Exposure,

    footer: Footer,
    gui: Anchor<CommandMessages>,
    gui_built_for: Option<(Entity, u32, u64, u64, (Layer, Option<Geome>))>, // TODO: This isn't good
    gui_bindings: Vec<Binding>,
    fabricator_ui: FabricatorUi,
    maneuver_ui: ManeuverModal,
    transfer_ui: TransferUi,
    game_over_ui: GameOverUi,
    emergency_banner: EmergencyBanner,
    geology: GeologyView,

    /// Whether or not all crew are dead
    game_over: bool,
}

impl Scene for Gameplay {
    /// Update the scene every tick
    fn update(&mut self, app: &App) -> SceneCommand {
        if app.input.key_pressed(Scancode::Escape) {
            self.close_top_modal();
        }

        let modal_open = self.fabricator_ui.is_shown()
            || self.maneuver_ui.is_shown()
            || self.transfer_ui.is_shown()
            || self.game_over_ui.is_shown();

        self.game_over_ui.update(app);

        if let Some(FabricatorAction {
            fabricator,
            part_id,
        }) = self.fabricator_ui.update(app)
        {
            self.sim.queue_build(fabricator, part_id);
        }

        let now = self.sim.clock().now();

        if let Some((craft, command)) = self.maneuver_ui.update(now, self.sim.world(), app) {
            self.sim.assign_command(craft, command);
        }

        if let Some(transfer_res) = self.transfer_ui.update(now, self.sim.world(), app) {
            match transfer_res {
                TransferResult::Start(from, to) => {
                    self.sim.start_transfer(from, to);
                    self.transfer_ui.rebuild(now, self.sim.world(), app);
                }
                TransferResult::Cancel(e) => {
                    self.sim.cancel_transfer(e);
                    self.transfer_ui.rebuild(now, self.sim.world(), app);
                }
            }
        }

        if !modal_open {
            // Handle all the messages from UI
            for msg in recv_msgs(app, &mut self.gui) {
                if !matches!(
                    msg,
                    // these messages don't pause
                    CommandMessages::ToggleGeology
                        | CommandMessages::ShowLayer { .. }
                        | CommandMessages::Isolate { .. }
                ) {
                    self.sim.pause();
                }
                match msg {
                    CommandMessages::OpenFabricator { fabricator_entity } => {
                        self.fabricator_ui.show(
                            self.sim.world(),
                            fabricator_entity,
                            self.sim.parts(),
                            self.sim.clock().now(),
                            app,
                        );
                    }
                    CommandMessages::CancelFabricator { fabricator_entity } => {
                        self.sim.cancel_build(fabricator_entity);
                    }
                    CommandMessages::ToggleFabricator { fabricator_entity } => {
                        self.sim.toggle_fabricator(fabricator_entity);
                    }
                    CommandMessages::CancelCommand { craft } => {
                        self.sim.cancel_command(craft);
                    }
                    CommandMessages::ToggleElectrolyzer {
                        electrolyzer_entity,
                    } => {
                        self.sim.toggle_electrolyzer(electrolyzer_entity);
                    }
                    CommandMessages::ToggleMiner { miner_entity } => {
                        self.sim.toggle_miner(miner_entity);
                    }
                    CommandMessages::ToggleSensor { sensor_entity } => {
                        self.sim.toggle_sensor(sensor_entity);
                    }
                    CommandMessages::ToggleGeology => {
                        self.geology.shown.set(!self.geology.shown.get());
                    }
                    CommandMessages::ShowLayer { layer } => {
                        self.geology.layer = layer;
                        // An isolated geome belongs to the layer that it came from
                        self.geology.isolated = None;
                        self.geology.shown.set(true);
                    }
                    CommandMessages::Isolate { geome } => {
                        // A second click on the isolated geome shows every geome again
                        self.geology.isolated =
                            (self.geology.isolated != Some(geome)).then_some(geome);
                        self.geology.shown.set(true);
                    }
                    CommandMessages::Undock { entity } => {
                        self.sim.undock(entity);
                    }
                    CommandMessages::SelectEntity { entity } => {
                        self.selection.set_selected(entity, app.seconds as f64);
                    }
                    CommandMessages::OpenManeuver { craft } => {
                        self.maneuver_ui
                            .show(craft, self.sim.clock().now(), self.sim.world(), app);
                    }
                    CommandMessages::OpenTransfer { craft } => {
                        self.transfer_ui
                            .show(craft, self.sim.clock().now(), self.sim.world(), app);
                    }
                }
            }

            for msg in self.footer.update(app) {
                match msg {
                    TurnMessages::TogglePlay => {
                        self.sim.toggle_play();
                        if !self.sim.clock().paused() {
                            self.footer.resumed();
                        }
                    }
                    TurnMessages::SpeedUp => self.sim.speed_up(),
                    TurnMessages::SlowDown => self.sim.slow_down(),
                }
            }
        }

        self.sim.step(1.0 / 60.0);
        self.apply_sim_effects(app);

        if !modal_open {
            self.handle_tab(app);
            self.rig
                .orbit_controls(app, self.selected_body_radius().unwrap_or(0.0));
            let selected = self.selection.selected_entity();
            if let Some(clicked) =
                self.picker
                    .update(self.sim.world(), &self.rig, selected, &self.markers, app)
            {
                self.selection.set_selected(clicked, app.seconds as f64);
            }
        }

        let focus = focus_point(self.sim.world(), self.selection.selected_entity());
        let framing = self.framing_distance(app);
        self.rig
            .update(focus, framing, self.selection.changed_at, app);

        let selected = self.selection.selected_entity();
        self.picker.sync_selected_tile(self.sim.world(), selected);

        let highlighted = selected.filter(|_| !self.rig.is_animating(app.seconds as f64));
        let sun = self.selection.bodies[0];
        let now = self.sim.clock().now();
        style_orbit_lines(self.sim.world_mut(), &self.rig, highlighted, sun, now, app);
        self.markers.update(
            self.sim.world(),
            &self.rig,
            selected,
            self.picker.hovered(),
            app,
        );

        self.scene.sync_models(self.sim.world(), self.rig.origin());
        let target = self
            .tiled_body()
            .filter(|_| self.geology.shown.get())
            .map(|body| GeologyTarget {
                body,
                layer: self.geology.layer,
                isolated: self.geology.isolated,
            });
        self.scene.sync_geology(self.sim.world(), target, app);

        let marks = timeline::build_marks(&self.sim);
        self.footer.set_marks(marks);
        self.sync_panel(modal_open, app);
        self.emergency_banner
            .sync(app, emergency_lines(self.sim.world(), now));

        SceneCommand::None
    }

    /// Render the scene to the screen when time allows
    fn render(&mut self, app: &App) {
        let font = app.renderer.get_font_id_from_name("font").unwrap();
        app.renderer.set_font(font);

        let focus = self
            .selection
            .selected_entity()
            .and_then(|selected| focus_body(self.sim.world(), selected));
        let progress = self.rig.swoosh_progress(app.seconds as f64);
        let exposure = self
            .exposure
            .update(focus, self.selection.changed_at, progress);

        self.scene
            .render(self.sim.world_mut(), &self.rig, exposure, app);
        self.markers.render(app);
        self.picker.render(self.sim.world(), &self.rig, app);

        // Draw GUI
        self.gui.render(app);
        self.footer.render(app);
        self.emergency_banner.render(app);
        self.fabricator_ui.render(app);
        self.maneuver_ui.render(app);
        self.transfer_ui.render(app);
        self.game_over_ui.render(app);
    }
}

impl Gameplay {
    /// Constructs a new Gameplay struct with everything setup
    pub fn new(app: &App) -> Result<Self, Error> {
        let tile_sets = load_assets(&app.renderer)?;
        let parts = PartRegistry::load_from_dir("res/parts");
        let NewGame {
            mut world,
            bodies,
            crafts,
            station,
        } = new_game(&parts, &tile_sets);

        // Give the generated world its models and orbit lines
        let mut models = ModelSet::<Entity>::new();
        for &body in &bodies {
            attach_body_model(&mut world, &app.renderer, &mut models, body);
            if world.get::<&ParentBody>(body).is_ok() {
                // skip the sun
                spawn_body_orbit_line(&mut world, body);
            }
        }

        for &craft in &crafts {
            if world.get::<&State>(craft).is_ok() {
                redraw_orbit(&mut world, craft, None);
            }
        }

        let mut selection = SelectionState::new(crafts, bodies, vec![]);
        selection.set_selected(station, f64::NEG_INFINITY);

        let body_scale = BodyScale::of(&world);
        let air = AirShells::new(&world, &app.renderer)?;

        let exposure = Exposure::new(&world);

        let mut retval = Self {
            sim: Sim::new(world, parts),

            rig: CameraRig::new(),
            scene: SceneRenderer::new(models, air, &app.renderer)?,
            picker: Picker::default(),
            markers: Markers::default(),
            body_scale,

            exposure,

            selection,

            footer: Footer::new(),
            gui: Anchor::new(container![], AnchorPoint::TopRight),
            gui_built_for: None,
            gui_bindings: vec![],
            fabricator_ui: FabricatorUi::new(),
            maneuver_ui: ManeuverModal::new(app),
            transfer_ui: TransferUi::new(),
            game_over_ui: GameOverUi::new(),
            emergency_banner: EmergencyBanner::new(),

            geology: GeologyView::new(),

            game_over: false,
        };

        retval.sync_panel(false, app);

        Ok(retval)
    }

    fn handle_tab(&mut self, app: &App) {
        if !app.input.key_pressed(Scancode::Tab) {
            return;
        }
        let shift = app.input.key_down(Scancode::LShift) || app.input.key_down(Scancode::RShift);
        if shift {
            self.selection.prev(app.seconds as f64);
        } else {
            self.selection.next(app.seconds as f64);
        }
    }

    fn gui_structure_key(&self) -> Option<(Entity, u32, u64, u64, (Layer, Option<Geome>))> {
        let sel = self.selection.selected_entity()?;
        let gen = self
            .sim
            .world()
            .get::<&PortHost>(sel)
            .map(|s| s.dock_gen)
            .unwrap_or(0);

        Some((
            sel,
            gen,
            self.sim.events().version(),
            panel_structure_bits(self.sim.world()),
            self.geology.layout_key(),
        ))
    }

    fn apply_sim_effects(&mut self, app: &App) {
        for effect in self.sim.drain_effects() {
            match effect {
                SimEffect::OrbitChanged { craft, soi_radius } => {
                    redraw_orbit(self.sim.world_mut(), craft, soi_radius);
                }
                SimEffect::OrbitCleared { craft } => {
                    replace_line_path(self.sim.world_mut(), craft, None);
                    self.sim.world_mut().remove_one::<State>(craft).ok();
                }
                SimEffect::CraftSpawned { craft } => {
                    self.selection.crafts.push(craft);
                }
                SimEffect::Focus { entity } => {
                    self.selection.set_selected(entity, app.seconds as f64);
                }
                SimEffect::Stopped { at } => self.footer.stopped_at(at),
                SimEffect::CrewLost { station, cause } => {
                    let name = self
                        .sim
                        .world()
                        .get::<&Named>(station)
                        .map(|n| n.name.clone())
                        .unwrap();
                    self.game_over_ui
                        .show(&name, cause, self.sim.clock().now(), app);

                    // Game over if nobody is left!
                    let crew_left: usize = self
                        .sim
                        .world()
                        .query::<&Station>()
                        .iter()
                        .map(|(_, s)| s.num_crew)
                        .sum();
                    if crew_left == 0 {
                        self.game_over = true;
                    }
                }
                SimEffect::DockFailed {
                    craft,
                    host,
                    failure,
                } => {
                    let now = self.sim.clock().now();
                    let mark = dock_failure_mark(self.sim.world(), craft, host, failure, now);
                    self.footer.dock_failed(mark);
                }
            }
        }
    }

    fn close_top_modal(&mut self) {
        if self.game_over_ui.is_shown() {
            self.game_over_ui.close();
        } else if self.transfer_ui.is_shown() {
            self.transfer_ui.close();
        } else if self.maneuver_ui.is_shown() {
            self.maneuver_ui.close();
        } else if self.fabricator_ui.is_shown() {
            self.fabricator_ui.close();
        }
    }

    fn selected_body_radius(&self) -> Option<f64> {
        let entity = camera_target(self.sim.world(), self.selection.selected_entity()?);
        let mut q = self.sim.world().query_one::<&Body>(entity).ok()?;
        let body = q.get()?;
        Some(body.body_radius)
    }

    /// Get the selected entity if it is a body with tiles
    fn tiled_body(&self) -> Option<Entity> {
        let body = self.selection.selected_entity()?;
        self.sim
            .world()
            .get::<&TileMap>(body)
            .is_ok_and(|tiles| !tiles.tris.is_empty())
            .then_some(body)
    }

    fn sync_panel(&mut self, modal_open: bool, app: &App) {
        let now = self.sim.clock().now();

        let footer_view = FooterView {
            now,
            paused: self.sim.clock().paused(),
            speed_label: self.sim.clock().rate_label(),
            can_speed_up: self.sim.clock().can_speed_up(),
            can_slow_down: self.sim.clock().can_slow_down(),
        };
        if self.footer.sync(app, &footer_view) {
            // The side panel's height depends on the footer's
            self.gui_built_for = None;
        }

        let key = self.gui_structure_key();
        if key != self.gui_built_for && !modal_open {
            self.gui_built_for = key;
            let ctx = PanelCtx {
                app,
                world: self.sim.world(),
                parts: self.sim.parts(),
                now,
                geology: &self.geology,
            };
            let (gui, bindings) =
                panel::build(&ctx, self.selection.selected_entity(), self.footer.height());
            self.gui = gui;
            self.gui_bindings = bindings;
        }

        for binding in &self.gui_bindings {
            binding.sync(self.sim.world(), now);
        }
    }

    fn framing_distance(&self, app: &App) -> Option<f64> {
        let selected = self.selection.selected_entity()?;
        let body = self.sim.world().get::<&Body>(selected).ok()?;
        let view_height = app.renderer.viewport().height;
        let px = self
            .body_scale
            .framed_px(body.body_radius, view_height / 2.0);
        Some(framing_distance(body.body_radius, px, view_height))
    }
}
