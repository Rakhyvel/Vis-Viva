use std::{cell::RefCell, rc::Rc};

use apricot::{
    app::App,
    geometry::rectangle::Rectangle,
    ui::{oklch, MsgQueue, UpdateCx, Widget},
};
use nalgebra_glm::{vec2, Vec2};

/// What the sensor sees, in grayscale
pub struct SensorView {
    // TODO: units?
    /// The shade of each pixel, or None for outside the field of view
    shades: Rc<RefCell<Vec<Option<f64>>>>,
    n: usize,
    rect: Rectangle,
}

impl SensorView {
    pub fn new(shades: Rc<RefCell<Vec<Option<f64>>>>, n: usize, size: f32) -> Self {
        Self {
            shades,
            n,
            rect: Rectangle::new(0.0, 0.0, size, size),
        }
    }
}

impl<Msg: Clone + 'static> Widget<Msg> for SensorView {
    fn overlay_update(&mut self, _cx: &UpdateCx, _msgq: &mut MsgQueue<Msg>) {}

    fn update(&mut self, _cx: &UpdateCx, _msgq: &mut MsgQueue<Msg>) {}

    fn render(&self, app: &App) {
        let cell = self.rect.size.x / self.n as f32;
        for (i, shade) in self.shades.borrow().iter().enumerate() {
            let Some(shade) = *shade else {
                continue;
            };
            let lightness = shade as f32;

            let corner = self.rect.pos + vec2((i % self.n) as f32, (i / self.n) as f32) * cell;
            app.renderer.fill_rect(
                Rectangle::new(corner.x, corner.y, cell, cell),
                oklch(lightness, 0.0, 0.0, 1.0),
            );
        }
    }

    fn measure(&self) -> Vec2 {
        self.rect.size
    }

    fn place(&mut self, area: Rectangle) {
        self.rect.pos = area.pos;
    }
}
