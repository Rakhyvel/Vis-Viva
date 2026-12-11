use std::{cell::RefCell, rc::Rc};

use apricot::{
    app::App,
    geometry::rectangle::Rectangle,
    ui::{MsgQueue, UpdateCx, Widget},
};
use nalgebra_glm::{vec2, vec4, Vec2};

use crate::sim::sensor::Pixel;

/// Draws the pixels that a sensor sees, with each tile in a different gray
pub struct SensorView {
    pixels: Rc<RefCell<Vec<Pixel>>>,
    n: usize,
    rect: Rectangle,
}

impl SensorView {
    pub fn new(pixels: Rc<RefCell<Vec<Pixel>>>, n: usize, size: f32) -> Self {
        Self {
            pixels,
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
        for (i, pixel) in self.pixels.borrow().iter().enumerate() {
            let gray = match pixel {
                Pixel::Outside => continue,
                Pixel::Space => 0.0,
                Pixel::Body(_) => 1.0,
            };
            let corner = self.rect.pos + vec2((i % self.n) as f32, (i / self.n) as f32) * cell;
            app.renderer.fill_rect(
                Rectangle::new(corner.x, corner.y, cell, cell),
                vec4(gray, gray, gray, 1.0),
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
