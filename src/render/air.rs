use std::collections::HashMap;

use apricot::{
    camera::floating_origin::FloatingOrigin,
    error::Error,
    model_set::Model,
    opengl::DrawOptions,
    render::{
        assets::{MeshId, ProgramId},
        target::{RenderTarget, TargetFormat},
        RenderContext,
    },
};
use hecs::{Entity, World};
use nalgebra_glm::{vec4, DVec3, Vec3};

use crate::{
    astro::units::METERS_PER_EARTH_RADIUS,
    sim::{
        atmosphere::Atmosphere,
        bodies::Body,
        optics::{Aerosol, Optics},
        world_position::WorldPosition,
    },
};

/// The texture units that the lookups are read from
const TRANSMITTANCE_UNIT: u32 = 3;
const MULTIPLE_UNIT: u32 = 4;
const SKY_LIGHT_UNIT: u32 = 5;
/// the sizes of the lookups, the same as in air.glsl
const TRANSMITTANCE_SIZE: (u32, u32) = (128, 64);
const MULTIPLE_SIZE: u32 = 32;
const SKY_LIGHT_SIZE: u32 = 32;
/// how many scale heights up the top of the air is, where it is about a millionth as thick as at the bottom
const TOP_SCALE_HEIGHTS: f64 = 14.0;
/// how much bigger than the top of the air the shell mesh is, so its flat faces do not cut into the air
const MESH_SLACK: f64 = 1.05;
/// Gives a stand-in albedo for the ground, for the light that it bounces back up into the air
const ROCK: [f64; 3] = [0.15; 3];

/// The air of one body and its lookups
struct Shell {
    optics: Optics,
    /// The radius of the ground or the cloud tops, in Earth radii
    radius: f64,
    /// The radius of the top of the air, in Earth radii
    top: f64,
    /// The albedo of what the air sits on
    floor: [f64; 3],
    /// Whether the floor hides what is under it, so the shell draws it
    opaque_floor: bool,
    transmittance: RenderTarget,
    multiple: RenderTarget,
    sky_light: RenderTarget,
}

impl Shell {
    fn new(body: &Body, air: &Atmosphere, renderer: &RenderContext) -> Result<Self, Error> {
        let optics = Optics::of(air, body.surface_gravity());
        let (floor, opaque_floor) = floor_of(&optics, body.tile_class().is_some());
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
        }

        let mut shells = HashMap::new();
        for (entity, (body, air)) in world.query::<(&Body, &Atmosphere)>().iter() {
            let shell = Shell::new(body, air, renderer)?;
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
                (pos, shell)
            })
            .collect();
        order.sort_by(|a, b| {
            (b.0 - origin.pos)
                .norm()
                .total_cmp(&(a.0 - origin.pos).norm())
        });

        for (pos, shell) in order {
            upload(renderer, self.program, shell);
            place(renderer, self.program, pos, origin);
            renderer
                .uniform(self.program, "u_opaque_floor")
                .set_i32(shell.opaque_floor as i32);
            bind(renderer, shell);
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
        place(renderer, self.ground_program, pos, origin);
        let shell = self.shells.get(&entity);
        renderer
            .uniform(self.ground_program, "u_has_air")
            .set_i32(shell.is_some() as i32);
        if let Some(shell) = shell {
            upload(renderer, self.ground_program, shell);
            bind(renderer, shell);
        }
    }
}

/// set where the body at `pos` is from the camera, and which way the sun is
fn place(renderer: &RenderContext, program: ProgramId, pos: DVec3, origin: FloatingOrigin) {
    let sun: Vec3 = nalgebra_glm::convert(-pos.normalize());
    renderer.uniform(program, "u_sun").set_vec3(&sun);
    renderer
        .uniform(program, "u_center")
        .set_vec3(&origin.relative(pos));
}

/// bind the lookups of `shell` to the texture units that the programs read them from
fn bind(renderer: &RenderContext, shell: &Shell) {
    renderer.bind_texture_unit(TRANSMITTANCE_UNIT, shell.transmittance.texture);
    renderer.bind_texture_unit(MULTIPLE_UNIT, shell.multiple.texture);
    renderer.bind_texture_unit(SKY_LIGHT_UNIT, shell.sky_light.texture);
}

/// Get the radius of the top of the air, in Earth radii, where both the gas and the haze have thinned out
fn top_of(optics: &Optics, radius: f64) -> f64 {
    let tallest = optics.haze.map_or(optics.scale_height, |haze| {
        haze.scale_height.max(optics.scale_height)
    });
    radius + TOP_SCALE_HEIGHTS * tallest / METERS_PER_EARTH_RADIUS
}

/// Get the albedo that the air sits on, and whether it hides what is under it
fn floor_of(optics: &Optics, tiled: bool) -> ([f64; 3], bool) {
    match optics.clouds {
        Some(tops) if tops.cover == 1.0 => (tops.albedo, true),
        // tiles draw their own ground, and patchy clouds come later
        _ => (ROCK, !tiled),
    }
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
        asymmetry: 0.0,
        scale_height: optics.scale_height,
    });
    set_f32("u_radius", shell.radius);
    set_f32("u_top", shell.top);
    set_vec3("u_rayleigh", to_vec3(optics.rayleigh, er));
    set_vec3("u_absorption", to_vec3(optics.absorption, er));
    set_f32("u_gas_height", optics.scale_height / er);
    set_vec3("u_haze_extinction", to_vec3(haze.extinction, er));
    set_vec3("u_haze_albedo", to_vec3(haze.albedo, 1.0));
    set_f32("u_haze_g", haze.asymmetry);
    set_f32("u_haze_height", haze.scale_height / er);
    set_vec3("u_floor", to_vec3(shell.floor, 1.0));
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
    use crate::sim::optics::CloudTops;

    fn optics(scale_height: f64, haze_height: Option<f64>, clouds: Option<CloudTops>) -> Optics {
        Optics {
            rayleigh: [0.0; 3],
            absorption: [0.0; 3],
            scale_height,
            haze: haze_height.map(|scale_height| Aerosol {
                extinction: [1e-5; 3],
                albedo: [0.9; 3],
                asymmetry: 0.6,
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
        };
        let optics = optics(5000.0, None, Some(deck));
        assert_eq!(floor_of(&optics, true), (deck.albedo, true));
    }

    #[test]
    fn tiles_show_their_own_ground_but_a_body_without_tiles_needs_the_shell_to_draw_one() {
        let patchy = CloudTops {
            albedo: [0.8; 3],
            cover: 0.67,
        };
        assert_eq!(
            floor_of(&optics(8400.0, None, Some(patchy)), true),
            (ROCK, false)
        );
        assert_eq!(floor_of(&optics(8400.0, None, None), false), (ROCK, true));
    }
}
