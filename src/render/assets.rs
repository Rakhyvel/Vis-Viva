use apricot::{error::Error, render::RenderContext};

use crate::{
    render::icosphere,
    sim::{
        bodies::{TileClass, TileSets},
        photometry,
    },
};

/// Object file data, used for meshes
pub const UV_DATA: &[u8] = include_bytes!("../../res/uv-sphere.obj");

pub const ICOSPHERES: [&str; TileClass::FINEST as usize + 1] =
    ["ico-20", "ico-80", "ico-320", "ico-1280"];

pub fn load_assets(renderer: &RenderContext) -> Result<TileSets, Error> {
    // Add programs to the renderer
    renderer.add_program_from_source(
        include_str!("../shaders/starbox.vert"), // TODO: Move these
        include_str!("../shaders/starbox.frag"),
        Some("starbox"),
    )?;
    let body = renderer.add_program_from_source(
        include_str!("shaders/body.vert"),
        glsl!(
            "shaders/tonemap.glsl",
            "shaders/air.glsl",
            "shaders/noise.glsl",
            "shaders/clouds.glsl",
            "shaders/body.frag"
        ),
        Some("body"),
    )?;
    renderer
        .uniform(body, "u_asymmetry")
        .set_f32(photometry::ASYMMETRY as f32);
    renderer
        .uniform(body, "u_surge")
        .set_f32(photometry::SURGE as f32);
    renderer
        .uniform(body, "u_surge_width")
        .set_f32(photometry::SURGE_WIDTH as f32);

    // Setup the mesh manager
    renderer.add_mesh_from_obj(UV_DATA, Some("uv"))?;

    let mut tile_sets = vec![];
    for (splits, name) in ICOSPHERES.into_iter().enumerate() {
        let ico = icosphere::generate(splits as u32);
        renderer.add_mesh_data(ico.mesh_data, Some(name));
        tile_sets.push(ico.tile_tris)
    }

    // Setup the texture manager
    renderer.add_texture_from_png("res/sun.png", Some("sun"))?;
    renderer.add_texture_from_png("res/venus.png", Some("venus"))?;
    renderer.add_texture_from_png("res/jupiter.png", Some("jupiter"))?;
    renderer.add_texture_from_png("res/uranus.png", Some("uranus"))?;
    renderer.add_texture_from_png("res/reticle.png", Some("reticle"))?;

    // Setup the font manager
    renderer.add_font("res/Consolas.ttf", "font", 15, sdl2::ttf::FontStyle::NORMAL)?;
    renderer.add_font(
        "res/Consolas.ttf",
        "font-small-bold",
        16,
        sdl2::ttf::FontStyle::BOLD,
    )?;
    renderer.add_font(
        "res/Consolas.ttf",
        "font-small-italic",
        16,
        sdl2::ttf::FontStyle::ITALIC,
    )?;
    renderer.add_font(
        "res/Consolas.ttf",
        "font-big",
        21,
        sdl2::ttf::FontStyle::BOLD,
    )?;

    Ok(TileSets(tile_sets))
}
