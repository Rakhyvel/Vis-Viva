use std::{cell::Cell, rc::Rc};

use apricot::{
    app::App,
    geometry::rectangle::Rectangle,
    ui::{MsgQueue, UpdateCx, Widget, STYLE},
};
use nalgebra_glm::{Vec2, Vec4};

/// A bar with a solid part and a striped part, each as a part of the full length
pub struct LegendBar {
    color: Vec4,
    solid: Rc<Cell<f32>>,
    striped: Rc<Cell<f32>>,
    rect: Rectangle,
}

impl LegendBar {
    pub fn new(color: Vec4, solid: Rc<Cell<f32>>, striped: Rc<Cell<f32>>, size: Vec2) -> Self {
        Self {
            color,
            solid,
            striped,
            rect: Rectangle {
                pos: Vec2::zeros(),
                size,
            },
        }
    }
}

impl<Msg: Clone + 'static> Widget<Msg> for LegendBar {
    fn overlay_update(&mut self, _cx: &UpdateCx, _msgq: &mut MsgQueue<Msg>) {}

    fn update(&mut self, _cx: &UpdateCx, _msgq: &mut MsgQueue<Msg>) {}

    fn render(&self, app: &App) {
        // the width of one stripe, and of the gap between the two parts
        const STRIPE: f32 = 2.0;
        let r = &app.renderer;
        let Rectangle { pos, size } = self.rect;
        r.fill_rect(self.rect, STYLE.surface_deep);

        let solid = (size.x * self.solid.get()).round();
        if solid > 0.0 {
            r.fill_rect(Rectangle::new(pos.x, pos.y, solid, size.y), self.color);
        }
        // The striped part starts after a gap, so that the two parts stay apart
        let start = if solid > 0.0 { solid + STRIPE } else { 0.0 };
        let end = (start + (size.x * self.striped.get()).round()).min(size.x);
        let mut x = start;
        while x < end {
            let width = STRIPE.min(end - x);
            r.fill_rect(Rectangle::new(pos.x + x, pos.y, width, size.y), self.color);
            x += 2.0 * STRIPE;
        }
    }

    fn measure(&self) -> Vec2 {
        self.rect.size
    }

    fn place(&mut self, area: Rectangle) {
        self.rect.pos = area.pos;
    }
}
