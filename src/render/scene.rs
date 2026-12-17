use apricot::{
    app::App,
    camera::floating_origin::FloatingOrigin,
    error::Error,
    model_set::{Model, ModelSet},
    render::{
        assets::{MeshId, TextureId},
        lighting::DirectionalLight,
        lines::LinePath,
        RenderContext,
    },
};
use hecs::{Entity, World};
use nalgebra_glm::{vec3, vec4, DVec3, Mat4, Vec3};

use crate::{
    render::{
        air::AirShells,
        assets::ICOSPHERES,
        camera::CameraRig,
        exposure::star_scale,
        geology::{GeologyOverlay, GeologyTarget},
        starbox::Starbox,
    },
    sim::{
        bodies::{Body, Category, Spin, TileClass},
        geomes::{CrustGeome, GeomeStack, SurfaceGeome, TrueGeomes},
        world_position::WorldPosition,
    },
};

pub struct SceneRenderer {
    /// the ghulith cannot awaken without your light
    light: DirectionalLight,
    models: ModelSet<Entity>,
    starbox: Starbox,
    geology: GeologyOverlay,
    air: AirShells,
}

/// Marks an entity that has a model in the `ModelSet`
/// Orbit entities don't have a model
pub struct SceneObject {
    /// Scale of the model
    pub scale: f32,
}

impl SceneRenderer {
    pub fn new(
        models: ModelSet<Entity>,
        air: AirShells,
        renderer: &RenderContext,
    ) -> Result<Self, Error> {
        Ok(Self {
            light: DirectionalLight::new(vec3(0.0, 0.0, 1.0), 2048)?,
            models,
            starbox: Starbox::new(renderer, 9000, vec3(1.0, 2.0, 4.0), 0.4)?,
            geology: GeologyOverlay::new(renderer)?,
            air,
        })
    }

    /// Draw that splish yo
    pub fn render(&mut self, world: &mut World, rig: &CameraRig, exposure: f32, app: &App) {
        app.renderer.set_camera(*rig.camera());
        self.air.set_exposure(&app.renderer, exposure);

        let to_sun = rig.origin().relative(DVec3::zeros()); // the sun is at the world origin
        self.light.cascades.set_direction(to_sun.normalize());
        app.renderer.set_light(Some(&self.light));
        app.renderer
            .shadow_pass(&mut self.light, |pass| self.models.draw_shadows(pass));

        app.renderer.clear(vec4(0.01, 0.01, 0.01, 1.0));

        let view = rig.view(app.renderer.aspect_ratio() as f64);
        let star_scale = star_scale(&view, app.window_size.y as f64);
        self.starbox.draw(&app.renderer, exposure, star_scale);

        let origin = rig.origin();
        let world: &World = world;
        let air = &self.air;
        self.models.draw_with(&app.renderer, |entity, model| {
            air.prepare_ground(world, entity, model, origin, &app.renderer);
        });

        self.air.draw(world, rig.origin(), &app.renderer);
        if let Some(model) = self.geology.body().and_then(|body| self.models.get(body)) {
            self.geology.draw(&app.renderer, model);
        }
        draw_line_paths(world, rig.origin(), app);
    }

    /// Move all the models so that their position is relative to the floating origin
    pub fn sync_models(&mut self, world: &World, origin: FloatingOrigin) {
        for (entity, (world_pos, scene_obj)) in
            world.query::<(&WorldPosition, &SceneObject)>().iter()
        {
            let scale = nalgebra_glm::scaling(&Vec3::repeat(scene_obj.scale));

            let turn = world.get::<&Spin>(entity).map_or(Mat4::identity(), |spin| {
                nalgebra_glm::rotation(spin.angle as f32, &Vec3::z())
            });

            self.models
                .set_transform(entity, origin.transform(world_pos.pos, turn * scale));
        }
    }

    pub fn sync_geology(&mut self, world: &World, target: Option<GeologyTarget>, app: &App) {
        self.geology.sync(world, target, &app.renderer);
    }
}

fn draw_line_paths(world: &World, origin: FloatingOrigin, app: &App) {
    for (_entity, (path, world_pos)) in world.query::<(&LinePath, &WorldPosition)>().iter() {
        app.renderer
            .draw_line_path(path, origin.transform(world_pos.pos, Mat4::identity()));
    }
}

/// Whether any body other than `entity` is between `eye` and `target`
pub fn is_occluded(world: &World, eye: DVec3, entity: Entity, target: DVec3) -> bool {
    let to_target = target - eye;
    let dist = to_target.norm();
    let dir = to_target / dist;

    for (other, (opos, obody)) in world.query::<(&WorldPosition, &Body)>().iter() {
        if other == entity {
            continue; // a body can never occlude itself
        }

        let c = opos.pos - eye;
        let along = c.dot(&dir);
        if along <= 0.0 || along >= dist {
            continue; // behind camera, or further away than the target
        }

        let perp_sq = c.norm_squared() - along * along;
        if perp_sq < obody.body_radius * obody.body_radius {
            return true;
        }
    }
    false
}

pub fn attach_body_model(
    world: &mut World,
    renderer: &RenderContext,
    models: &mut ModelSet<Entity>,
    entity: Entity,
) {
    let body = *world.get::<&Body>(entity).unwrap();
    let mesh_name = body
        .tile_class()
        .map_or("uv", |class| ICOSPHERES[class.0 as usize]);
    let mesh_id = renderer.get_mesh_id_from_name(mesh_name).unwrap();
    let (texture_id, program) = if body.tile_class().is_some() {
        let geomes = world
            .get::<&TrueGeomes>(entity)
            .expect("every body with tiles gets geomes");
        let program = renderer
            .get_program_id_from_name("body")
            .expect("load_assets adds the body program");
        (geome_texture(&geomes, renderer), Some(program))
    } else {
        (body_texture(&body, renderer), None)
    };
    let r = body.body_radius;
    attach_model(
        world, renderer, models, entity, mesh_id, texture_id, r as f32,
    );
    models.set_program(entity, program);
}

/// Add a model for `entity` to `models` and to the BVH, and give it a `SceneObject` with the same scale
fn attach_model(
    world: &mut World,
    renderer: &RenderContext,
    models: &mut ModelSet<Entity>,
    entity: Entity,
    mesh_id: MeshId,
    texture_id: TextureId,
    scale: f32,
) {
    let transform = nalgebra_glm::scaling(&Vec3::repeat(scale));
    models.insert(renderer, entity, Model::new(mesh_id, texture_id, transform));
    world
        .insert_one(entity, SceneObject { scale })
        .expect("attach_model is only called on live entities");
}

fn body_texture(body: &Body, renderer: &RenderContext) -> TextureId {
    let name = if body.category == Category::Star {
        "sun"
    } else if !body.is_giant() {
        "venus"
    } else if body.temperature > 120.0 {
        "jupiter"
    } else {
        "uranus"
    };
    renderer.get_texture_id_from_name(name).unwrap()
}

fn geome_texture(geomes: &TrueGeomes, renderer: &RenderContext) -> TextureId {
    let pixels: Vec<u8> = geomes
        .0
        .iter()
        .flat_map(|stack| {
            let [r, g, b] = geome_color(*stack);
            let w = (stack.single_scattering_albedo() * 255.0).round() as u8;
            [r, g, b, w]
        })
        .collect();
    renderer.create_texture_rgba(geomes.0.len() as u32, 1, &pixels)
}

/// Roughly what a tile looks like from orbit
pub(crate) fn geome_color(stack: GeomeStack) -> [u8; 3] {
    const SPACE_WEATHERED: [u8; 3] = [110, 100, 90];
    let crust = match stack.crust {
        CrustGeome::Ice => [175, 205, 230],
        CrustGeome::Mafic => [55, 60, 75],
        CrustGeome::Anorthositic => [205, 205, 200],
        CrustGeome::Basaltic => [60, 60, 65],
        CrustGeome::Silicate => [205, 165, 135],
    };

    match stack.surface {
        None => crust,
        // Ground up crust, darkened and reddened by the solar wind
        Some(SurfaceGeome::Regolith) => mix(crust, SPACE_WEATHERED, 0.5),
        // Freshly dug crust the solar wind hasn't darkened yet
        Some(SurfaceGeome::ImpactEjecta) => mix(crust, [255, 255, 255], 0.6),
        Some(SurfaceGeome::WaterIce) => [235, 245, 255],
    }
}

pub(crate) fn ground_albedo(geomes: &TrueGeomes) -> Option<[f64; 3]> {
    if geomes.0.is_empty() {
        return None;
    }
    let n = geomes.0.len() as f64;
    Some(geomes.0.iter().fold([0.0; 3], |sum, stack| {
        let color = geome_color(*stack);
        std::array::from_fn(|c| sum[c] + (color[c] as f64 / 255.0).powf(2.2) / n)
    }))
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::geomes::MantleGeome;

    #[test]
    fn regolith_keeps_the_maria_darker_than_the_highlands() {
        let regolith_over = |crust| GeomeStack {
            surface: Some(SurfaceGeome::Regolith),
            crust,
            mantle: MantleGeome::Iron,
        };
        let brightness = |[r, g, b]: [u8; 3]| r as u32 + g as u32 + b as u32;
        let maria = geome_color(regolith_over(CrustGeome::Mafic));
        let highlands = geome_color(regolith_over(CrustGeome::Anorthositic));
        assert!(brightness(maria) < brightness(highlands));
    }

    #[test]
    fn the_ground_albedo_is_the_average_of_the_tiles_in_linear_light() {
        let bare = |crust| GeomeStack {
            surface: None,
            crust,
            mantle: MantleGeome::Iron,
        };
        let albedo = |stacks| ground_albedo(&TrueGeomes(stacks)).expect("the body has tiles");
        let ice = albedo(vec![bare(CrustGeome::Ice)]);
        let basalt = albedo(vec![bare(CrustGeome::Basaltic)]);
        let half = albedo(vec![bare(CrustGeome::Ice), bare(CrustGeome::Basaltic)]);
        assert!((half[1] - (ice[1] + basalt[1]) / 2.0).abs() < 1e-12);
        assert_eq!(ground_albedo(&TrueGeomes(vec![])), None);
    }
}
