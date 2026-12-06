use apricot::{
    app::App,
    camera::floating_origin::FloatingOrigin,
    geometry::rectangle::Rectangle,
    model_set::{Model, ModelSet},
    render::{
        assets::{MeshId, TextureId},
        lighting::DirectionalLight,
        lines::LinePath,
        RenderContext,
    },
};
use hecs::{Entity, World};
use nalgebra_glm::{vec2, vec3, vec4, DVec3, Vec3};

use crate::{
    render::{camera::CameraRig, starbox::Starbox},
    sim::{
        bodies::{Body, Category, SurfaceTile, TileClass},
        world_position::WorldPosition,
    },
};

pub struct SceneRenderer {
    /// The sun's light source
    light: DirectionalLight,
    models: ModelSet<Entity>,
    starbox: Starbox,
}

/// Marks an entity as having a model in the scene's ModelSet. Lets us exclude orbit entities, which don't have a model
pub struct SceneObject {
    /// Scale of the model
    pub scale: f32,
}

impl SceneRenderer {
    pub fn new(models: ModelSet<Entity>) -> Self {
        Self {
            light: DirectionalLight::new(vec3(0.0, 0.0, 1.0), 2048)
                .expect("couldn't create the directional light"), // very rare
            models,
            starbox: Starbox::new(9000, vec3(1.0, 2.0, 4.0), 0.4),
        }
    }

    pub fn models_mut(&mut self) -> &mut ModelSet<Entity> {
        &mut self.models
    }

    /// Draw that splish yo
    pub fn render(&mut self, world: &mut World, rig: &CameraRig, app: &App) {
        app.renderer.set_camera(rig.camera().inner);

        let to_sun = -nalgebra_glm::convert::<DVec3, Vec3>(rig.world_pos());
        self.light.cascades.set_direction(to_sun.normalize());
        app.renderer.set_light(Some(&self.light));
        app.renderer
            .shadow_pass(&mut self.light, |pass| self.models.draw_shadows(pass));

        app.renderer.clear(vec4(0.01, 0.01, 0.01, 1.0));
        self.starbox.draw(app);
        draw_dots(world, rig, app);
        self.models.draw(&app.renderer);
        draw_line_paths(world, rig.world_pos(), app);
    }

    pub fn sync_models(&mut self, world: &World, camera_pos: DVec3) {
        let origin = FloatingOrigin::new(camera_pos);
        for (entity, (world_pos, scene_obj)) in
            world.query::<(&WorldPosition, &SceneObject)>().iter()
        {
            let scale = nalgebra_glm::scaling(&Vec3::repeat(scene_obj.scale));
            self.models
                .set_transform(entity, origin.transform(world_pos.pos, scale));
        }
    }
}

fn draw_line_paths(world: &World, camera_pos: DVec3, app: &App) {
    let origin = FloatingOrigin::new(camera_pos);
    for (_entity, (path, world_pos)) in world.query::<(&LinePath, &WorldPosition)>().iter() {
        let transform = nalgebra_glm::translation(&origin.relative(world_pos.pos));
        app.renderer.draw_line_path(path, transform);
    }
}

fn draw_dots(world: &World, rig: &CameraRig, app: &App) {
    for (entity, (world_pos, scene_obj)) in world
        .query::<hecs::Without<(&WorldPosition, &SceneObject), &SurfaceTile>>()
        .iter()
    {
        let relative_pos = world_pos.pos - rig.world_pos();
        if let Some(screen) = rig.world_to_screen(relative_pos, app) {
            let rect = Rectangle {
                pos: screen,
                size: vec2(2.0, 2.0),
            };
            let radius = world
                .get::<&Body>(entity)
                .map(|b| b.body_radius)
                .unwrap_or(0.0);

            if rig.apparent_radius_px(radius, relative_pos.norm(), app) < 2.0
                && !is_occluded(world, rig.world_pos(), entity, relative_pos)
            {
                app.renderer.fill_rect(rect, vec4(1.0, 1.0, 1.0, 1.0));
            }
        }
    }
}

pub fn is_occluded(world: &World, camera_pos: DVec3, entity: Entity, relative_pos: DVec3) -> bool {
    let dist = relative_pos.norm();
    let dir = relative_pos / dist;

    for (other, (opos, obody)) in world.query::<(&WorldPosition, &Body)>().iter() {
        if other == entity {
            continue; // body never occludes itself
        }

        let c = opos.pos - camera_pos;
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
    let mesh_name = match body.tile_class() {
        None => "uv",
        Some(TileClass::Dwarf) => "ico-20",
        Some(TileClass::Sub) => "ico-80",
        Some(TileClass::Large) => "ico-320",
    };
    let mesh_id = renderer.get_mesh_id_from_name(mesh_name).unwrap();
    let texture_id = body_texture(&body, renderer);
    let r = body.body_radius;
    attach_model(
        world, renderer, models, entity, mesh_id, texture_id, r as f32,
    );
}

pub fn attach_craft_model(
    world: &mut World,
    renderer: &RenderContext,
    models: &mut ModelSet<Entity>,
    craft: Entity,
) {
    let mesh_id = renderer.get_mesh_id_from_name("cone").unwrap();
    let texture_id = renderer.get_texture_id_from_name("europa").unwrap();
    attach_model(world, renderer, models, craft, mesh_id, texture_id, 0.01);
}

/// Insert a ModelComponent and a BVH node for `entity`.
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
    if body.category == Category::Star {
        return renderer.get_texture_id_from_name("sun").unwrap();
    }

    if body.gaseous() {
        if !body.is_giant() {
            renderer.get_texture_id_from_name("venus").unwrap()
        } else if body.temperature > 120.0 {
            renderer.get_texture_id_from_name("jupiter").unwrap()
        } else {
            renderer.get_texture_id_from_name("uranus").unwrap()
        }
    } else {
        if body.habitable() {
            renderer.get_texture_id_from_name("earth").unwrap()
        } else if body.temperature < 200.0 {
            renderer.get_texture_id_from_name("europa").unwrap()
        } else {
            renderer.get_texture_id_from_name("moon").unwrap()
        }
    }
}
