use std::{cell::Cell, rc::Rc};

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
    render::geology::{composition, overlay_color, Composition, FADED, OTHER, UNKNOWN},
    sim::{
        classifier::KnownGeomes,
        geomes::{Geome, Layer},
    },
};

const WIDTH: f32 = 280.0;

/// What the geology overlay and the legend show
pub struct GeologyView {
    /// Whether the overlay shows on the globe
    pub shown: Rc<Cell<bool>>,
    /// The layer that the overlay and the legend show
    pub layer: Layer,
    /// The one geome that keeps its color on the globe, or None to color every geome
    pub isolated: Option<Geome>,
}

impl GeologyView {
    pub fn new() -> Self {
        Self {
            shown: Rc::new(Cell::new(false)),
            layer: Layer::Crust, // idk you got a better default, buster?
            isolated: None,
        }
    }

    /// Get the parts of the view that change what the panel holds
    pub fn layout_key(&self, world: &World, selected: Entity) -> LayoutKey {
        // only bodies have KnownGeomes, so anything else has no legend rows
        let rows = world.get::<&KnownGeomes>(selected).map_or(vec![], |known| {
            legend_geomes(&composition(&known, self.layer), self.isolated)
        });
        LayoutKey {
            layer: self.layer,
            isolated: self.isolated,
            rows,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutKey {
    layer: Layer,
    isolated: Option<Geome>,
    /// The geomes that have a row in the legend
    rows: Vec<Geome>,
}

fn legend_geomes(parts: &Composition, isolated: Option<Geome>) -> Vec<Geome> {
    parts
        .geomes
        .iter()
        .filter(|&&(geome, solid, shared)| solid + shared > 0.0 || isolated == Some(geome))
        .map(|&(geome, _, _)| geome)
        .collect()
}

pub(super) fn geology_section(ctx: &PanelCtx, body: Entity) -> Section {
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

    let isolated = ctx.geology.isolated;
    let known = ctx
        .world
        .get::<&KnownGeomes>(body)
        .expect("every body has KnownGeomes");
    let rows = legend_geomes(&composition(&known, layer), isolated);
    let geomes: Vec<_> = rows
        .into_iter()
        .map(|geome| {
            let color = panel_color(overlay_color(geome));
            // The bars match the globe, where every geome but the isolated one fades
            let bar = if isolated.is_some_and(|i| i != geome) {
                panel_color(FADED)
            } else {
                color
            };
            (
                geome,
                legend_row(isolate_button(ctx, geome), color, bar, &mut out),
            )
        })
        .collect();

    let other_color = panel_color(OTHER);
    let other = legend_row(plain_name(ctx, "Other"), other_color, other_color, &mut out);
    let unknown_color = panel_color(UNKNOWN[0]);
    let unknown = legend_row(
        plain_name(ctx, "Unknown"),
        unknown_color,
        unknown_color,
        &mut out,
    );
    let unmapped = legend_row(
        plain_name(ctx, "Unmapped"),
        STYLE.text_disabled,
        STYLE.text_disabled,
        &mut out,
    );

    out.bindings
        .push(Binding::new(move |world: &World, _now: EphemerisTime| {
            let known = world
                .get::<&KnownGeomes>(body)
                .expect("every body has KnownGeomes");
            let parts = composition(&known, layer);
            // look each row up by its geome, since the rows hold only some of the geomes of the layer
            for (geome, (solid_part, striped_part)) in &geomes {
                let &(_, solid, shared) = parts
                    .geomes
                    .iter()
                    .find(|(g, _, _)| g == geome)
                    .expect("the composition holds every geome of the layer");
                solid_part.set(solid as f32);
                striped_part.set(shared as f32);
            }
            other.1.set(parts.other as f32);
            unknown.1.set(parts.unknown as f32);

            unmapped.0.set(parts.unmapped as f32);
        }));

    out
}

fn legend_row(
    name: impl Widget<CommandMessages> + 'static,
    swatch: Vec4,
    bar: Vec4,
    out: &mut Section,
) -> (Rc<Cell<f32>>, Rc<Cell<f32>>) {
    let solid = Rc::new(Cell::new(0.0));
    let striped = Rc::new(Cell::new(0.0));
    let swatch = Container::<CommandMessages>::new(vec![])
        .background_color(swatch)
        .fixed_size(vec2(10.0, 10.0));
    out.push(
        container![
            container![swatch, name]
                .flow(Flow::Horizontal)
                .cross_align(Align::Center)
                .padding(vec2(0.0, 0.0))
                .gap(2.0),
            LegendBar::new(bar, solid.clone(), striped.clone(), vec2(140.0, 8.0)),
        ]
        .flow(Flow::Horizontal)
        .justify(Justify::SpaceBetween)
        .cross_align(Align::Center)
        .fixed_width(WIDTH)
        .padding(vec2(0.0, 0.0)),
    );
    (solid, striped)
}

fn isolate_button(ctx: &PanelCtx, geome: Geome) -> Button<CommandMessages> {
    let font = ctx.app.renderer.get_font_id_from_name("font").unwrap();
    let look = if ctx.geology.isolated == Some(geome) {
        ButtonLook::accented(&STYLE)
    } else {
        ButtonLook::ghost(&STYLE)
    };
    Button::fit(geome.name(), font, &ctx.app.renderer, vec2(4.0, 1.0))
        .look(look)
        .on_click(CommandMessages::Isolate { geome })
}

/// Makes the name of a legend row that a player cannot click, in line with the names that a player can click
fn plain_name(ctx: &PanelCtx, name: &str) -> Container<CommandMessages> {
    container![key_label(name, ctx.app)].padding(vec2(4.0, 1.0))
}

/// Gives a panel color from the bytes of an overlay color
fn panel_color([r, g, b]: [u8; 3]) -> Vec4 {
    vec4(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}
