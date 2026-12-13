use std::{cell::RefCell, rc::Rc};

use apricot::{
    app::App,
    geometry::rectangle::Rectangle,
    ui::{oklch, MsgQueue, UpdateCx, Widget},
};
use nalgebra_glm::{vec2, vec4, Vec2};

use crate::sim::sensor::Pixel;

/// What the sensor sees, in grayscale
pub struct SensorView {
    // TODO: units?
    /// The light from each pixel, or None for outside the field of view
    brightness: Rc<RefCell<Vec<Option<f64>>>>,
    n: usize,
    rect: Rectangle,
}

impl SensorView {
    pub fn new(brightness: Rc<RefCell<Vec<Option<f64>>>>, n: usize, size: f32) -> Self {
        Self {
            brightness,
            n,
            rect: Rectangle::new(0.0, 0.0, size, size),
        }
    }
}

impl<Msg: Clone + 'static> Widget<Msg> for SensorView {
    fn overlay_update(&mut self, _cx: &UpdateCx, _msgq: &mut MsgQueue<Msg>) {}

    fn update(&mut self, _cx: &UpdateCx, _msgq: &mut MsgQueue<Msg>) {}

    fn render(&self, app: &App) {
        const WHITE: f64 = 0.8;

        let cell = self.rect.size.x / self.n as f32;
        for (i, brightness) in self.brightness.borrow().iter().enumerate() {
            let Some(brightness) = *brightness else {
                continue;
            };
            let lightness = (brightness / WHITE).min(1.0).cbrt() as f32;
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
