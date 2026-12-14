/// Joins GLSL files into one shader under the version line, so shaders can share code
macro_rules! glsl {
    ($($file:literal),+ $(,)?) => {
        concat!("#version 330 core\n", $(include_str!($file), "\n"),+)
    };
}

pub mod air;
pub mod assets;
pub mod camera;
pub mod exposure;
pub mod geology;
pub mod icosphere;
pub mod markers;
pub mod orbit_lines;
pub mod picking;
pub mod scene;
pub mod starbox;
