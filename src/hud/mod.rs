use std::cell::RefCell;

use apricot::{
    app::App,
    container,
    ui::{
        Align, Bound, BoundText, Button, ButtonLook, Container, Flow, Justify, Label, Widget, STYLE,
    },
};
use hecs::World;
use nalgebra_glm::{vec2, Vec4};

use crate::{astro::epoch::EphemerisTime, hud::panel::CommandMessages};

pub mod emergency;
pub mod fabricator;
pub mod footer;
pub mod format;
pub mod game_over;
pub mod legend_bar;
pub mod maneuver;
pub mod panel;
pub mod porkchop_picker;
pub mod sensor_view;
pub mod timeline;
pub mod transfer;

pub struct Binding(Box<dyn Fn(&World, EphemerisTime)>);

const ROW_GAP: f32 = 8.0;
const BLOCK_GAP: f32 = 16.0;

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

    fn into_group(self) -> Section {
        let group = Container::new(self.widgets)
            .padding(vec2(0.0, 0.0))
            .gap(2.0);
        Section {
            widgets: vec![Box::new(group)],
            bindings: self.bindings,
        }
    }

    fn into_block(self) -> Section {
        let block = Container::new(self.widgets)
            .padding(vec2(0.0, 0.0))
            .gap(ROW_GAP);
        Section {
            widgets: vec![Box::new(block)],
            bindings: self.bindings,
        }
    }
}

/// Make a label that names a value
pub fn key_label(text: &str, app: &App) -> Label {
    let font = app
        .renderer
        .get_font_id_from_name("font")
        .expect("font is loaded at app startup");
    Label::new(text, font, &app.renderer).color(STYLE.text_secondary)
}

/// Make a label that names a group of rows
pub fn header_label(text: &str, app: &App) -> Label {
    let font = app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .expect("font is loaded at app startup");
    Label::new(text.to_uppercase(), font, &app.renderer).color(STYLE.text)
}

/// keepin it amish up in here
pub fn plain_button<Msg: Clone + 'static>(text: &str, msg: Msg, app: &App) -> Button<Msg> {
    let font = app
        .renderer
        .get_font_id_from_name("font")
        .expect("font is laoded at app startup");
    Button::fit(text, font, &app.renderer, vec2(8.0, 4.0)).on_click(msg)
}

pub fn primary_button<Msg: Clone + 'static>(text: &str, msg: Msg, app: &App) -> Button<Msg> {
    plain_button(text, msg, app).look(ButtonLook::accented(&STYLE))
}

pub fn stat_row<Msg: Clone + 'static>(
    key: &str,
    value: impl Into<BoundText>,
    value_color: impl Into<Bound<Vec4>>,
    width: f32,
    app: &App,
) -> Container<Msg> {
    let font = app.renderer.get_font_id_from_name("font").unwrap();
    container!(
        key_label(key, app),
        Label::new(value, font, &app.renderer).color(value_color),
    )
    .flow(Flow::Horizontal)
    .justify(Justify::SpaceBetween)
    .cross_align(Align::Center)
    .fixed_width(width)
    .padding(vec2(0.0, 0.0))
}
