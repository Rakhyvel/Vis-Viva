use std::cell::RefCell;

use apricot::{
    app::App,
    container,
    ui::{Align, BoundText, Container, Flow, Justify, Label, Widget, STYLE},
};
use hecs::World;
use nalgebra_glm::{vec2, Vec4};

use crate::{astro::epoch::EphemerisTime, hud::panel::CommandMessages};

pub mod emergency;
pub mod fabricator;
pub mod footer;
pub mod format;
pub mod game_over;
pub mod maneuver;
pub mod panel;
pub mod porkchop_picker;
pub mod timeline;
pub mod transfer;

pub struct Binding(Box<dyn Fn(&World, EphemerisTime)>);

impl Binding {
    pub fn new(f: impl Fn(&World, EphemerisTime) + 'static) -> Self {
        Self(Box::new(f))
    }

    pub fn sync(&self, world: &World, now: EphemerisTime) {
        (self.0)(world, now)
    }
}

/// Writes `value` into a bound string only when it differs, so bound labels don't re-measure every frame
pub fn set_if_changed(cell: &RefCell<String>, value: String) {
    if *cell.borrow() != value {
        *cell.borrow_mut() = value;
    }
}

#[derive(Default)]
struct Section {
    pub widgets: Vec<Box<dyn Widget<CommandMessages>>>,
    pub bindings: Vec<Binding>,
}

impl Section {
    fn push(&mut self, w: impl Widget<CommandMessages> + 'static) {
        self.widgets.push(Box::new(w));
    }

    fn merge(&mut self, other: Section) {
        self.widgets.extend(other.widgets);
        self.bindings.extend(other.bindings);
    }

    fn into_card(self) -> Section {
        let c = Container::new(self.widgets)
            .fixed_width(280.0)
            .border(STYLE.border, 1.0);
        Section {
            widgets: vec![Box::new(c)],
            bindings: self.bindings,
        }
    }
}

pub fn stat_row<Msg: Clone + 'static>(
    key: &str,
    value: impl Into<BoundText>,
    value_color: Vec4,
    width: f32,
    app: &App,
) -> Container<Msg> {
    let font = app.renderer.get_font_id_from_name("font").unwrap();
    let font_small = app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    container!(
        Label::new(key, font_small, &app.renderer).color(STYLE.text_secondary),
        Label::new(value, font, &app.renderer).color(value_color),
    )
    .flow(Flow::Horizontal)
    .justify(Justify::SpaceBetween)
    .cross_align(Align::Center)
    .fixed_width(width)
    .padding(vec2(0.0, 0.0))
}

/// Create a heading that has a bit of top-margin
pub fn heading<Msg: Clone + 'static>(text: impl Into<BoundText>, app: &App) -> Container<Msg> {
    let font = app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    container![
        Container::new(vec![]).fixed_size(vec2(0.0, 12.0)), // cheeky little trick for a spacer
        Label::new(text, font, &app.renderer).color(STYLE.text_secondary),
    ]
    .padding(vec2(0.0, 0.0))
    .gap(0.0)
}
