use apricot::{
    app::App,
    container,
    ui::{layout, recv_msgs, Align, Button, Label, Modal, Rule, Widget, STYLE},
};
use nalgebra_glm::{vec2, vec4};

use crate::{astro::epoch::EphemerisTime, hud::plain_button, sim::resources::Resource};

#[derive(Clone)]
enum GameOverMessages {
    Close,
}

pub struct GameOverUi {
    modal: Modal<GameOverMessages>,
}

impl GameOverUi {
    pub fn new() -> Self {
        Self {
            modal: Modal::new(container!()),
        }
    }

    pub fn show(&mut self, station: &str, cause: Resource, when: EphemerisTime, app: &App) {
        let font = app.renderer.get_font_id_from_name("font").unwrap();
        let font_big = app.renderer.get_font_id_from_name("font-big").unwrap();
        const WIDTH: f32 = 320.0;

        let reason = match cause {
            Resource::Oxygen => "The oxygen ran out.",
            Resource::Water => "The water ran out.",
            Resource::Energy => "Power failed, and life support with it.",
            Resource::Hydrogen => unreachable!("hydrogen isn't life critical?"),
        };

        self.modal = Modal::new(
            container![
                Label::new("CREW LOST", font_big, &app.renderer).color(STYLE.negative),
                Rule::horizontal(WIDTH),
                Label::new(format!("{station}: {reason}"), font, &app.renderer),
                Label::new(
                    when.short_date().unwrap_or("???".into()),
                    font,
                    &app.renderer
                )
                .color(STYLE.text_secondary),
                plain_button("Close", GameOverMessages::Close, app),
            ]
            .cross_align(Align::Center)
            .background_color(STYLE.surface)
            .border(STYLE.border, 1.0)
            .padding(vec2(12.0, 12.0)),
        )
        .backdrop(vec4(0.0, 0.0, 0.0, 0.6))
        .shown(true);
        layout(app, &mut self.modal);
    }

    pub fn update(&mut self, app: &App) {
        for msg in recv_msgs(app, &mut self.modal) {
            match msg {
                GameOverMessages::Close => self.close(),
            }
        }
    }

    pub fn render(&self, app: &App) {
        self.modal.render(app);
    }

    pub fn is_shown(&self) -> bool {
        self.modal.is_shown()
    }

    pub fn close(&mut self) {
        self.modal.set_shown(false);
    }
}
