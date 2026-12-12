use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use apricot::{
    container,
    ui::{Align, Button, ButtonLook, Container, Flow, Justify, Toggle, Widget, STYLE},
};
use hecs::{Entity, World};
use nalgebra_glm::{vec2, vec4, Vec4};

use crate::{
    astro::epoch::EphemerisTime,
    hud::{
        header_label, key_label,
        legend_bar::LegendBar,
        panel::{CommandMessages, PanelCtx},
        Binding, Section,
    },
    render::geology::{overlay_color, HIDDEN, OTHER},
    sim::{
        bodies::TileMap,
        classifier::{composition, layer_knowledge, Knowledge},
        geomes::Layer,
        sensor::Observations,
    },
};

const WIDTH: f32 = 280.0;

/// What the geology overlay and the legend show, so that both read the same knowledge
pub struct GeologyView {
    /// Whether the overlay shows on the globe
    pub shown: Rc<Cell<bool>>,
    /// The layer that the overlay and the legend show
    pub layer: Layer,
    /// What the sensors know about that layer of each tile of the selected body
    pub tiles: Rc<RefCell<Vec<Knowledge>>>,
    /// The body and layer of `tiles`, and the time of the last build
    built: Option<(Entity, Layer, f64)>,
}

impl GeologyView {
    pub fn new() -> Self {
        Self {
            shown: Rc::new(Cell::new(false)),
            layer: Layer::Crust,
            tiles: Rc::new(RefCell::new(vec![])),
            built: None,
        }
    }

    /// Rebuild the knowledge of `body` a few times each second, or empties it if `body` is None
    pub fn sync(&mut self, world: &World, body: Option<Entity>, seconds: f64) {
        // how often the knowledge catches up with new readings
        const REBUILD_S: f64 = 0.25;

        let Some(body) = body else {
            self.built = None;
            self.tiles.borrow_mut().clear();
            return;
        };
        let fresh = self.built.is_some_and(|(b, layer, at)| {
            b == body && layer == self.layer && seconds - at < REBUILD_S
        });
        if fresh {
            return;
        }

        let observations = world
            .get::<&Observations>(body)
            .expect("every body has Observations");
        let tiles = world
            .get::<&TileMap>(body)
            .expect("every body has a TileMap")
            .tris
            .len();
        *self.tiles.borrow_mut() = layer_knowledge(&observations, tiles, self.layer);
        self.built = Some((body, self.layer, seconds));
    }
}

/// Make the geology section of a body panel, with a tab for each layer and a legend that adds up the stripes on the globe
pub(super) fn geology_section(ctx: &PanelCtx) -> Section {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let layer = ctx.geology.layer;

    let mut out = Section::default();
    out.push(
        container![
            header_label("Geology", ctx.app),
            Toggle::new(
                "On globe",
                ctx.geology.shown.clone(),
                font,
                &ctx.app.renderer
            )
            .on_toggle(CommandMessages::ToggleGeology),
        ]
        .flow(Flow::Horizontal)
        .justify(Justify::SpaceBetween)
        .cross_align(Align::Center)
        .fixed_width(WIDTH)
        .padding(vec2(0.0, 0.0)),
    );

    let tabs: Vec<Box<dyn Widget<CommandMessages>>> = Layer::ALL
        .iter()
        .map(|&tab| {
            let look = if tab == layer {
                ButtonLook::accented(&STYLE)
            } else {
                ButtonLook::normal(&STYLE)
            };
            Box::new(
                Button::fit(tab.name(), font, &ctx.app.renderer, vec2(8.0, 4.0))
                    .look(look)
                    .on_click(CommandMessages::ShowLayer { layer: tab }),
            ) as Box<dyn Widget<CommandMessages>>
        })
        .collect();
    out.push(
        Container::new(tabs)
            .flow(Flow::Horizontal)
            .padding(vec2(0.0, 0.0))
            .gap(4.0),
    );

    let geomes: Vec<_> = layer
        .geomes()
        .into_iter()
        .map(|geome| {
            legend_row(
                ctx,
                geome.name(),
                panel_color(overlay_color(geome)),
                &mut out,
            )
        })
        .collect();
    let other = legend_row(ctx, "Other", panel_color(OTHER), &mut out);
    let hidden = legend_row(ctx, "Hidden", panel_color(HIDDEN[0]), &mut out);
    let unmapped = legend_row(ctx, "Unmapped", STYLE.text_disabled, &mut out);

    let tiles = ctx.geology.tiles.clone();
    out.bindings
        .push(Binding::new(move |_world: &World, _now: EphemerisTime| {
            let parts = composition(&tiles.borrow(), layer);
            for (&(_, solid, shared), (solid_part, striped_part)) in
                parts.geomes.iter().zip(&geomes)
            {
                solid_part.set(solid as f32);
                striped_part.set(shared as f32);
            }
            other.1.set(parts.other as f32);
            hidden.1.set(parts.hidden as f32);
            unmapped.0.set(parts.unmapped as f32);
        }));

    out
}

/// Makes one legend row, and gives the cells that set its solid part and its striped part
fn legend_row(
    ctx: &PanelCtx,
    name: &str,
    color: Vec4,
    out: &mut Section,
) -> (Rc<Cell<f32>>, Rc<Cell<f32>>) {
    let solid = Rc::new(Cell::new(0.0));
    let striped = Rc::new(Cell::new(0.0));
    let swatch = Container::<CommandMessages>::new(vec![])
        .background_color(color)
        .fixed_size(vec2(10.0, 10.0));
    out.push(
        container![
            container![swatch, key_label(name, ctx.app)]
                .flow(Flow::Horizontal)
                .cross_align(Align::Center)
                .padding(vec2(0.0, 0.0))
                .gap(6.0),
            LegendBar::new(color, solid.clone(), striped.clone(), vec2(140.0, 8.0)),
        ]
        .flow(Flow::Horizontal)
        .justify(Justify::SpaceBetween)
        .cross_align(Align::Center)
        .fixed_width(WIDTH)
        .padding(vec2(0.0, 0.0)),
    );
    (solid, striped)
}

/// Gives a panel color from the bytes of an overlay color
fn panel_color([r, g, b]: [u8; 3]) -> Vec4 {
    vec4(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}
