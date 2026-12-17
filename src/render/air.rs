use std::{collections::HashMap, f32::consts::PI};

use apricot::{
    camera::floating_origin::FloatingOrigin,
    error::Error,
    geometry::tri::Tri,
    model_set::Model,
    opengl::DrawOptions,
    render::{
        assets::{MeshId, ProgramId, TextureId},
        target::{RenderTarget, TargetFormat},
        RenderContext,
    },
};
use hecs::{Entity, World};
use nalgebra_glm::{vec4, DVec3, Vec3};
use rayon::iter::{IntoParallelIterator, ParallelIterator};

use crate::{
    astro::units::METERS_PER_EARTH_RADIUS,
    render::scene::ground_albedo,
    sim::{
        atmosphere::Atmosphere,
        bodies::{Body, Spin, TileMap},
        geomes::TrueGeomes,
        optics::{Aerosol, CloudTops, Optics},
        weather,
        world_position::WorldPosition,
    },
};

/// The texture units that the lookups are read from
const TRANSMITTANCE_UNIT: u32 = 3;
const MULTIPLE_UNIT: u32 = 4;
const SKY_LIGHT_UNIT: u32 = 5;
const GROUND_UNIT: u32 = 6;
/// the sizes of the lookups, the same as in air.glsl
const TRANSMITTANCE_SIZE: (u32, u32) = (128, 64);
const MULTIPLE_SIZE: u32 = 32;
const SKY_LIGHT_SIZE: u32 = 32;
const GROUND_SIZE: (u32, u32) = (1024, 512);
/// how many scale heights up the top of the air is, where it is about a millionth as thick as at the bottom
const TOP_SCALE_HEIGHTS: f64 = 14.0;
/// how much bigger than the top of the air the shell mesh is, so its flat faces do not cut into the air
const MESH_SLACK: f64 = 1.05;
/// Gives a stand-in albedo for the ground of a body without tiles
pub(crate) const ROCK: [f64; 3] = [0.15; 3];

/// The air of one body and its lookups
struct Shell {
    optics: Optics,
    /// The radius of the ground or the cloud tops, in Earth radii
    radius: f64,
    /// The radius of the top of the air, in Earth radii
    top: f64,
    ground_albedo: [f64; 3],
    /// The albedo of what the air sits on
    floor: [f64; 3],
    /// Whether the floor hides what is under it, so the shell draws it
    opaque_floor: bool,
    transmittance: RenderTarget,
    multiple: RenderTarget,
    sky_light: RenderTarget,
    ground: Option<TextureId>,

    /// how many bands lie between the poles
    bands: f64,
    /// how many cells the air turns over in between the equator and a pole
    cells: f64,
    seed: Vec3,
}

impl Shell {
    fn new(
        entity: Entity,
        body: &Body,
        air: &Atmosphere,
        ground: Option<TextureId>,
        ground_albedo: [f64; 3],
        renderer: &RenderContext,
    ) -> Result<Self, Error> {
        let optics = Optics::of(air, body.surface_gravity());
        let (floor, opaque_floor) = floor_of(&optics, ground_albedo, ground.is_some());
        let (width, height) = TRANSMITTANCE_SIZE;
        Ok(Self {
            radius: body.body_radius,
            top: top_of(&optics, body.body_radius),
            optics,
            floor,
            opaque_floor,
            transmittance: renderer.create_render_target_with(width, height, TargetFormat::Hdr)?,
            multiple: renderer.create_render_target_with(
                MULTIPLE_SIZE,
                MULTIPLE_SIZE,
                TargetFormat::Hdr,
            )?,
            sky_light: renderer.create_render_target_with(SKY_LIGHT_SIZE, 1, TargetFormat::Hdr)?,
            ground,
            ground_albedo,
            bands: weather::jets(
                body.equilibrium_temperature(),
                body.rotation_period_hours,
                body.body_radius,
            ),
            cells: weather::cells(body.rotation_period_hours, body.body_radius),
            seed: seed_of(entity),
        })
    }
}

/// The air of every body that has one
pub struct AirShells {
    shells: HashMap<Entity, Shell>,
    program: ProgramId,
    mesh: MeshId,
    ground_program: ProgramId,
}

impl AirShells {
    /// Work out the light in the air of every body in `world` that has air
    pub fn new(world: &World, renderer: &RenderContext) -> Result<Self, Error> {
        let lut_program =
            |frag| renderer.add_program_from_source(include_str!("shaders/lut.vert"), frag, None);
        let transmittance_program =
            lut_program(glsl!("shaders/air.glsl", "shaders/transmittance.frag"))?;
        let multiple_program = lut_program(glsl!("shaders/air.glsl", "shaders/multiple.frag"))?;
        let program = renderer.add_program_from_source(
            include_str!("shaders/shell.vert"),
            glsl!(
                "shaders/tonemap.glsl",
                "shaders/air.glsl",
                "shaders/noise.glsl",
                "shaders/clouds.glsl",
                "shaders/shell.frag"
            ),
            None,
        )?;
        let sky_light_program = lut_program(glsl!("shaders/air.glsl", "shaders/sky_light.frag"))?;
        let ground_program = renderer
            .get_program_id_from_name("body")
            .expect("load_assets adds the body program");

        for program in [
            transmittance_program,
            multiple_program,
            sky_light_program,
            program,
            ground_program,
        ] {
            renderer
                .uniform(program, "u_transmittance_lut")
                .set_i32(TRANSMITTANCE_UNIT as i32);
            renderer
                .uniform(program, "u_multiple_lut")
                .set_i32(MULTIPLE_UNIT as i32);
            renderer
                .uniform(program, "u_sky_light_lut")
                .set_i32(SKY_LIGHT_UNIT as i32);
            renderer
                .uniform(program, "u_ground_lut")
                .set_i32(GROUND_UNIT as i32);
        }

        // bodies with the same tiles share one ground lookup
        let mut grounds: HashMap<usize, TextureId> = HashMap::new();
        let mut shells = HashMap::new();
        for (entity, (body, air, tiles, geomes)) in world
            .query::<(&Body, &Atmosphere, &TileMap, &TrueGeomes)>()
            .iter()
        {
            let ground = (!tiles.tris.is_empty()).then(|| {
                *grounds
                    .entry(tiles.tris.len())
                    .or_insert_with(|| ground_texture(&tiles.tris, renderer))
            });
            let albedo = ground_albedo(geomes).unwrap_or(ROCK);
            let shell = Shell::new(entity, body, air, ground, albedo, renderer)?;
            // the multiple scattering is worked out from the transmittance
            bake(
                renderer,
                transmittance_program,
                &shell,
                &shell.transmittance,
            );
            renderer.bind_texture_unit(TRANSMITTANCE_UNIT, shell.transmittance.texture);
            bake(renderer, multiple_program, &shell, &shell.multiple);
            renderer.bind_texture_unit(MULTIPLE_UNIT, shell.multiple.texture);
            bake(renderer, sky_light_program, &shell, &shell.sky_light);
            shells.insert(entity, shell);
        }
        Ok(Self {
            shells,
            program,
            mesh: renderer
                .get_mesh_id_from_name("uv")
                .expect("load_assets adds the uv sphere"),
            ground_program,
        })
    }

    pub fn draw(&self, world: &World, origin: FloatingOrigin, renderer: &RenderContext) {
        let options = DrawOptions {
            depth_write: false,
            culling: false,
            premultiplied: true,
            ..Default::default()
        };
        let mut order: Vec<_> = self
            .shells
            .iter()
            .map(|(&entity, shell)| {
                let pos = world
                    .get::<&WorldPosition>(entity)
                    .expect("every body has a WorldPosition")
                    .pos;
                let spin = *world.get::<&Spin>(entity).expect("every body has a Spin");
                (pos, spin, shell)
            })
            .collect();
        order.sort_by(|a, b| {
            (b.0 - origin.pos)
                .norm()
                .total_cmp(&(a.0 - origin.pos).norm())
        });

        for (pos, spin, shell) in order {
            upload(renderer, self.program, shell);
            place(renderer, self.program, pos, spin, origin);
            renderer
                .uniform(self.program, "u_opaque_floor")
                .set_i32(shell.opaque_floor as i32);
            bind(renderer, self.program, shell);
            let scale = nalgebra_glm::scaling(&Vec3::repeat((shell.top * MESH_SLACK) as f32));
            renderer.draw_mesh_with_program(
                self.program,
                self.mesh,
                origin.transform(pos, scale),
                &options,
            );
        }
    }

    pub fn prepare_ground(
        &self,
        world: &World,
        entity: Entity,
        model: &Model,
        origin: FloatingOrigin,
        renderer: &RenderContext,
    ) {
        if model.program != Some(self.ground_program) {
            return;
        }
        let pos = world
            .get::<&WorldPosition>(entity)
            .expect("every model is a body with a WorldPosition")
            .pos;
        let spin = *world.get::<&Spin>(entity).expect("every body has a Spin");
        place(renderer, self.ground_program, pos, spin, origin);
        let shell = self.shells.get(&entity);
        renderer
            .uniform(self.ground_program, "u_has_air")
            .set_i32(shell.is_some() as i32);
        if let Some(shell) = shell {
            upload(renderer, self.ground_program, shell);
            bind(renderer, self.ground_program, shell);
        }
    }

    pub fn set_exposure(&self, renderer: &RenderContext, exposure: f32) {
        for program in [self.program, self.ground_program] {
            renderer.uniform(program, "u_exposure").set_f32(exposure);
        }
    }
}

/// Set where the body at `pos` is from the camera, how far it has turned, and which way its sun is
fn place(
    renderer: &RenderContext,
    program: ProgramId,
    pos: DVec3,
    spin: Spin,
    origin: FloatingOrigin,
) {
    // the sun is at the world origin
    let sun: Vec3 = nalgebra_glm::convert(-pos.normalize());
    renderer.uniform(program, "u_sun").set_vec3(&sun);
    renderer
        .uniform(program, "u_center")
        .set_vec3(&origin.relative(pos));
    // undo the turn that the model gets from its spin
    let turn = nalgebra_glm::mat4_to_mat3(&nalgebra_glm::rotation(-spin.angle as f32, &Vec3::z()));
    renderer.uniform(program, "u_turn").set_mat3(&turn);
}

/// Bind the lookups of `shell` to the texture units that `program` reads them from
fn bind(renderer: &RenderContext, program: ProgramId, shell: &Shell) {
    renderer.bind_texture_unit(TRANSMITTANCE_UNIT, shell.transmittance.texture);
    renderer.bind_texture_unit(MULTIPLE_UNIT, shell.multiple.texture);
    renderer.bind_texture_unit(SKY_LIGHT_UNIT, shell.sky_light.texture);
    renderer
        .uniform(program, "u_faceted")
        .set_i32(shell.ground.is_some() as i32);
    if let Some(ground) = shell.ground {
        renderer.bind_texture_unit(GROUND_UNIT, ground);
    }
}

/// make the lookup of how far out the flat `tris` are in each direction of the body's own frame
fn ground_texture(tris: &[Tri], renderer: &RenderContext) -> TextureId {
    let (width, height) = GROUND_SIZE;
    let reach = reaches(tris);
    let pixels: Vec<u8> = (0..height)
        .into_par_iter()
        .flat_map_iter(|row| {
            let lat = ((row as f32 + 0.5) / height as f32 - 0.5) * PI;
            let reach = &reach;
            (0..width).flat_map(move |col| {
                let lon = ((col as f32 + 0.5) / width as f32 - 0.5) * 2.0 * PI;
                let dir = [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()];
                // two bytes, so the air can tell heights far smaller than the dips apart
                let bits = (ground_radius(reach, dir) * 65535.0).round() as u16;
                [(bits >> 8) as u8, (bits & 0xFF) as u8, 0, 255]
            })
        })
        .collect();
    let texture = renderer.create_texture_rgba(width, height, &pixels);
    renderer.get_texture_from_id(texture).set_smooth(true);
    texture
}

fn reaches(tris: &[Tri]) -> Vec<[f32; 3]> {
    tris.iter()
        .map(|tri| (tri.normal() / tri.normal().dot(&tri.v0())).into())
        .collect()
}

fn ground_radius(reach: &[[f32; 3]], dir: [f32; 3]) -> f32 {
    // the tile that dir goes out through has the nearest plane, the same rule as TileMap::tile_at
    let nearest = reach
        .iter()
        .map(|r| r[0] * dir[0] + r[1] * dir[1] + r[2] * dir[2])
        .fold(0.0, f32::max);
    (1.0 / nearest).min(1.0)
}

/// Get the radius of the top of the air, in Earth radii, where both the gas and the haze have thinned out
fn top_of(optics: &Optics, radius: f64) -> f64 {
    let tallest = optics.haze.map_or(optics.scale_height, |haze| {
        haze.scale_height.max(optics.scale_height)
    });
    radius + TOP_SCALE_HEIGHTS * tallest / METERS_PER_EARTH_RADIUS
}

/// Get the color of the clouds and surface
fn floor_of(optics: &Optics, ground: [f64; 3], tiled: bool) -> ([f64; 3], bool) {
    let hidden = optics.clouds.is_some_and(|tops| tops.cover == 1.0);
    (optics.floor_under(ground), hidden || !tiled)
}

/// Get a seed for the weather, given the entity
fn seed_of(entity: Entity) -> Vec3 {
    let h = entity.to_bits().get().wrapping_mul(0x9E37_79B9_7F4A_7C15); // idk where this comes from
    Vec3::new(
        (h & 0x3FF) as f32,
        ((h >> 10) & 0x3FF) as f32,
        ((h >> 20) & 0x3FF) as f32,
    )
}

/// Set the air uniforms of `program` to the air of `shell`, in Earth radii
fn upload(renderer: &RenderContext, program: ProgramId, shell: &Shell) {
    let er = METERS_PER_EARTH_RADIUS;
    let to_vec3 = |v: [f64; 3], scale: f64| Vec3::from(v.map(|x| (x * scale) as f32));
    let set_f32 = |name: &str, value: f64| renderer.uniform(program, name).set_f32(value as f32);
    let set_vec3 = |name: &str, value: Vec3| renderer.uniform(program, name).set_vec3(&value);

    let optics = &shell.optics;
    // clear air has a haze of nothing
    let haze = optics.haze.unwrap_or(Aerosol {
        extinction: [0.0; 3],
        albedo: [0.0; 3],
        asymmetry: [0.0; 3],
        scale_height: optics.scale_height,
    });
    set_f32("u_radius", shell.radius);
    set_f32("u_top", shell.top);
    set_vec3("u_rayleigh", to_vec3(optics.rayleigh, er));
    set_vec3("u_absorption", to_vec3(optics.absorption, er));
    set_f32("u_gas_height", optics.scale_height / er);
    set_vec3("u_haze_extinction", to_vec3(haze.extinction, er));
    set_vec3("u_haze_albedo", to_vec3(haze.albedo, 1.0));
    set_vec3("u_haze_g", to_vec3(haze.asymmetry, 1.0));
    set_f32("u_haze_height", haze.scale_height / er);
    set_vec3("u_ground_albedo", to_vec3(shell.ground_albedo, 1.0));
    set_vec3("u_floor", to_vec3(shell.floor, 1.0));

    let tops = optics
        .clouds
        // hey jimmy give me a pie with nuthin' on it
        .unwrap_or(CloudTops {
            // nuthin'?!
            albedo: [0.0; 3],
            cover: 0.0,
            contrast: [0.0; 3],
        });
    set_vec3("u_cloud", to_vec3(tops.albedo, 1.0));
    set_f32("u_cover", tops.cover);
    set_vec3("u_contrast", to_vec3(tops.contrast, 1.0));
    set_f32("u_bands", shell.bands);
    set_f32("u_cells", shell.cells);
    set_vec3("u_seed", shell.seed);
}

/// Draw `program` into `target` once, for the air of `shell`
fn bake(renderer: &RenderContext, program: ProgramId, shell: &Shell, target: &RenderTarget) {
    upload(renderer, program, shell);
    renderer.render_to_target(target, vec4(0.0, 0.0, 0.0, 1.0), || {
        renderer.draw_fullscreen(program)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render::icosphere, sim::optics::CloudTops};

    fn optics(scale_height: f64, haze_height: Option<f64>, clouds: Option<CloudTops>) -> Optics {
        Optics {
            rayleigh: [0.0; 3],
            absorption: [0.0; 3],
            scale_height,
            haze: haze_height.map(|scale_height| Aerosol {
                extinction: [1e-5; 3],
                albedo: [0.9; 3],
                asymmetry: [0.6; 3],
                scale_height,
            }),
            clouds,
        }
    }

    #[test]
    fn the_top_of_earths_air_is_about_a_hundred_km_up() {
        let top = top_of(&optics(8400.0, None, None), 1.0);
        let km = (top - 1.0) * METERS_PER_EARTH_RADIUS / 1000.0;
        assert!((100.0..130.0).contains(&km));
    }

    #[test]
    fn haze_that_reaches_higher_than_the_gas_raises_the_top() {
        let clear = top_of(&optics(20_000.0, None, None), 0.4);
        let hazy = top_of(&optics(20_000.0, Some(100_000.0), None), 0.4);
        assert!(hazy - 0.4 > 4.0 * (clear - 0.4));
    }

    #[test]
    fn a_deck_of_cloud_over_everything_is_a_floor_that_hides_the_ground() {
        let deck = CloudTops {
            albedo: [0.94, 0.95, 0.91],
            cover: 1.0,
            contrast: [0.0, 0.0, 0.0],
        };
        let optics = optics(5000.0, None, Some(deck));
        assert_eq!(floor_of(&optics, ROCK, true), (deck.albedo, true));
    }

    #[test]
    fn tiles_show_their_own_ground_but_a_body_without_tiles_needs_the_shell_to_draw_one() {
        let patchy = CloudTops {
            albedo: [0.8; 3],
            cover: 0.67,
            contrast: [0.0, 0.0, 0.0],
        };
        let (floor, opaque) = floor_of(&optics(8400.0, None, Some(patchy)), ROCK, true);
        assert!(!opaque);
        // the air bounces light off the clouds over the tiles
        assert!(ROCK[0] < floor[0] && floor[0] < patchy.albedo[0]);
        assert_eq!(
            floor_of(&optics(8400.0, None, None), ROCK, false),
            (ROCK, true)
        );
    }

    /// Gets how far the middle of the first tile dips under the ball, as a share of the radius
    fn dip(subdivisions: u32) -> f32 {
        let tris = icosphere::generate(subdivisions).tile_tris;
        let tri = tris[0];
        let middle = ((tri.v0() + tri.v1() + tri.v2()) / 3.0).normalize();
        1.0 - ground_radius(&reaches(&tris), middle.into())
    }

    #[test]
    fn the_ground_of_an_icosahedron_dips_to_its_inradius_but_its_corners_touch_the_ball() {
        let tris = icosphere::generate(0).tile_tris;
        // an icosahedron with its corners on a unit ball has an inradius of 0.7947
        assert!((dip(0) - (1.0 - 0.7947)).abs() < 1e-3);
        let corner = tris[0].v0().normalize();
        assert!((ground_radius(&reaches(&tris), corner.into()) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn finer_icospheres_dip_less() {
        assert!(dip(3) < dip(2) && dip(2) < dip(1) && dip(1) < dip(0));
        // about a third of a percent for the tiles of the largest bodies
        assert!((0.002..0.006).contains(&dip(3)));
    }

    #[test]
    fn bright_ground_between_the_clouds_bounces_more_light_into_the_air() {
        let patchy = CloudTops {
            albedo: [0.8; 3],
            cover: 0.5,
            contrast: [0.0; 3],
        };
        let optics = optics(8400.0, None, Some(patchy));
        let (rock, _) = floor_of(&optics, ROCK, true);
        let (ice, _) = floor_of(&optics, [0.7; 3], true);
        assert!(ice[0] > rock[0]);
    }
}
