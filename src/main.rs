mod astro;
mod generation;
mod hud;
mod render;
mod scenes;
mod sim;

use apricot::{
    app::{run, AppConfig},
    error::Error,
};
use nalgebra_glm::I32Vec2;
use scenes::gameplay::Gameplay;

fn main() -> Result<(), Error> {
    // Start Apricot's game loop
    run(
        AppConfig {
            title: "Vis-Viva",
            window_size: I32Vec2::new(1536, 864),
            escape_quits: false,
            ..Default::default()
        },
        Gameplay::new,
    )
}
