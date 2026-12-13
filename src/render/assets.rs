use apricot::{error::Error, render::RenderContext};

use crate::{
    render::icosphere,
    sim::{bodies::TileSets, photometry},
};

/// Object file data, used for meshes
pub const UV_DATA: &[u8] = include_bytes!("../../res/uv-sphere.obj");
pub const CONE_DATA: &[u8] = include_bytes!("../../res/cone.obj");

pub fn load_assets(renderer: &RenderContext) -> Result<TileSets, Error> {
    // Add programs to the renderer
    renderer.add_program_from_source(
        include_str!("../shaders/starbox.vert"), // TODO: Move these
        include_str!("../shaders/starbox.frag"),
        Some("starbox"),
    )?;
    let body = renderer.add_program_from_source(
        include_str!("shaders/body.vert"),
        include_str!("shaders/body.frag"),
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
    renderer.add_mesh_from_obj(CONE_DATA, Some("cone"))?;

    let ico_20 = icosphere::generate(0); // 20-face icosphere for dwarf bodies
    let ico_80 = icosphere::generate(1); // 80-face icosphere for mars-like sub-earths
    let ico_320 = icosphere::generate(2); // 320-face icosphere for large rocky bodies
    renderer.add_mesh_data(ico_20.mesh_data, Some("ico-20"));
    renderer.add_mesh_data(ico_80.mesh_data, Some("ico-80"));
    renderer.add_mesh_data(ico_320.mesh_data, Some("ico-320"));

    // Setup the texture manager
    renderer.add_texture_from_png("res/sun.png", Some("sun"))?;
    renderer.add_texture_from_png("res/venus.png", Some("venus"))?;
    renderer.add_texture_from_png("res/jupiter.png", Some("jupiter"))?;
    renderer.add_texture_from_png("res/europa.png", Some("europa"))?; // TODO: Don't draw craft with this man cmon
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

    Ok(TileSets {
        dwarf: ico_20.tile_tris,
        sub: ico_80.tile_tris,
        large: ico_320.tile_tris,
    })
}
