use apricot::{
    app::App,
    geometry::{ray::Ray, rectangle::Rectangle, sphere::Sphere},
    input::MouseButton,
    render::{
        assets::TextureId,
        lines::{LineFade, LinePath, LineStyle},
    },
};
use hecs::{Entity, World};
use nalgebra_glm::{rotate_z_vec3, vec2, vec4, Mat4, Vec2, Vec3};

use crate::{
    render::{
        camera::{camera_target, CameraRig},
        scene::{is_occluded, SceneObject},
    },
    sim::{
        bodies::{Body, Spin, SurfaceTile, TileMap},
        hierarchy::{Landed, Named, ParentBody},
        propulsion::Craft,
        world_position::WorldPosition,
    },
};

/// What's under the mouse, plus the reticles and tile outlines that show it
#[derive(Default)]
pub struct Picker {
    /// Craft, building, or body under the mouse this frame
    hovered: Option<Entity>,
    /// Tile under the mouse on the focused body
    hovered_tile: Option<(Entity, usize, LinePath)>,
    /// Tile below the selected building or landed craft, or the last empty tile clicked
    selected_tile: Option<(Entity, usize, LinePath)>,
    /// Last bare tile clicked. Stays lit while its body is selected
    clicked_tile_key: Option<(Entity, usize)>,
}

/// A tile on a body, and the outline buffer drawn around it
type TileOutline = (Entity, usize, LinePath);

#[derive(Clone, Copy, PartialEq)]
enum HoverKind {
    Craft,
    Body,
}

impl Picker {
    pub fn update(
        &mut self,
        world: &World,
        rig: &CameraRig,
        selected: Option<Entity>,
        app: &App,
    ) -> Option<Entity> {
        self.hovered = None;
        let craft = self.hover(world, rig, HoverKind::Craft, app);
        let tile = self.hover_tile(world, rig, selected, app);
        let body = self.hover(world, rig, HoverKind::Body, app);
        craft.or(tile).or(body)
    }

    pub fn sync_selected_tile(&mut self, world: &World, selected: Option<Entity>) {
        let key = self.selected_tile_key(world, selected);

        if key.is_none() {
            // clear the clicked tile
            self.clicked_tile_key = None;
        }

        let want = key.and_then(|(b, i)| tile_outline_vertices(world, b, i).map(|v| (b, i, v)));
        sync_tile_path(&mut self.selected_tile, want, 1.0);
    }

    pub fn render(&self, world: &World, rig: &CameraRig, selected: Option<Entity>, app: &App) {
        let reticle = app.renderer.get_texture_id_from_name("reticle").unwrap();

        // A selected craft sits dead center once the camera finishes swooshing to it
        if let Some(entity) = selected {
            let centered =
                world.get::<&Craft>(entity).is_ok() && camera_target(world, entity) == entity;
            if !rig.is_animating(app.seconds as f64) && centered {
                let center = vec2(app.window_size.x as f32, app.window_size.y as f32) * 0.5;
                draw_reticle(reticle, center, app);
            }
        }

        // The hovered thin, if it's too small to see and not behind a body
        if let (Some(hovered), Some(selected)) = (self.hovered, selected) {
            if hovered != selected {
                let pos = world.get::<&WorldPosition>(hovered).unwrap().pos;
                let radius = world.get::<&Body>(hovered).map_or(0.0, |b| b.body_radius);

                if let Some(screen_pos) = rig.world_to_screen(pos, app) {
                    let too_small = rig.apparent_radius_px(radius, pos, app) < 2.0;
                    let occluded_by_something_else =
                        is_occluded(world, rig.world_pos(), hovered, pos);

                    if too_small && !occluded_by_something_else {
                        draw_reticle(reticle, screen_pos, app);
                        let named = world.get::<&Named>(hovered).unwrap();
                        app.renderer.draw_text(
                            screen_pos + vec2(8.0, 8.0),
                            &named.name,
                            vec4(1.0, 1.0, 1.0, 1.0),
                        );
                    }
                }
            }
        }

        self.render_tile_outlines(world, rig, app);
    }

    fn hover(
        &mut self,
        world: &World,
        rig: &CameraRig,
        kind: HoverKind,
        app: &App,
    ) -> Option<Entity> {
        if self.hovered.is_some() {
            return None; // something with higher priority is already hovered
        }

        for (entity, (world_pos, _scene_obj)) in world
            .query::<hecs::Without<(&WorldPosition, &SceneObject), &SurfaceTile>>()
            .iter()
        {
            let body = world.get::<&Body>(entity);
            if body.is_ok() != (kind == HoverKind::Body) {
                continue;
            }
            let Some(screen_pos) = rig.world_to_screen(world_pos.pos, app) else {
                continue;
            };

            let radius = body.map_or(0.0, |b| b.body_radius);
            let dist_px = nalgebra_glm::l2_norm(&(screen_pos - app.input.mouse_pos));
            if dist_px < rig.apparent_radius_px(radius, world_pos.pos, app).max(16.0) {
                self.hovered = Some(entity);
                return app.input.take_click().then_some(entity);
            }
        }
        None
    }

    fn hover_tile(
        &mut self,
        world: &World,
        rig: &CameraRig,
        selected: Option<Entity>,
        app: &App,
    ) -> Option<Entity> {
        let pick = self.pick_tile(world, rig, selected, app);
        let mut clicked = None;

        if let Some((body, index, _)) = &pick {
            let occupant = world
                .get::<&TileMap>(*body)
                .unwrap()
                .occupant(*index as u32);
            if occupant.is_some() {
                self.hovered = occupant
            }

            // unlike craft and bodies, a click on a bare tile is remembered but not consumed
            if app.input.mouse_clicked(MouseButton::Left) && !app.input.is_click_consumed() {
                self.clicked_tile_key = Some((*body, *index));
                if occupant.is_some() {
                    clicked = occupant;
                    app.input.consume_click();
                }
            }
        }

        sync_tile_path(&mut self.hovered_tile, pick, 0.45);
        clicked
    }

    fn pick_tile(
        &self,
        world: &World,
        rig: &CameraRig,
        selected: Option<Entity>,
        app: &App,
    ) -> Option<(Entity, usize, Vec<Vec3>)> {
        if self.hovered.is_some() {
            return None; // something with higher priority is already hovered
        }

        let selected = selected?;
        let body_entity = if world.get::<&Body>(selected).is_ok() {
            selected
        } else {
            // tile entities select their body
            world.get::<&ParentBody>(selected).ok()?.id
        };

        let mut q = world
            .query_one::<(&Body, &WorldPosition, &TileMap, &Spin)>(body_entity)
            .ok()?;
        let (body, pos, tile_map, spin) = q.get()?;
        if body.gaseous() {
            return None; // gas giants don't have tiles
        }

        // Is the mouse over the body at all?
        let center = rig.origin().relative(pos.pos); // in camera space
        let sphere = Sphere {
            center,
            radius: body.body_radius as f32,
        };
        let mouse_ray = rig.mouse_ray(app);
        sphere.raycast(&mouse_ray, 0.0_f32..f32::INFINITY)?;

        // Nearest tile the ray hits, in the body's unit-sphere space
        let r = body.body_radius as f32 * 1.002;
        let back = -spin.angle as f32;
        let local_ray = Ray::new(
            rotate_z_vec3(&((mouse_ray.origin() - center) / r), back),
            rotate_z_vec3(&mouse_ray.dir(), back),
        );
        let (index, _) = tile_map
            .tris
            .iter()
            .enumerate()
            .filter_map(|(i, tri)| {
                tri.raycast(&local_ray, 0.0_f32..f32::INFINITY)
                    .map(|t| (i, t))
            })
            .min_by(|a, b| a.1.t.total_cmp(&b.1.t))?;

        Some((
            body_entity,
            index,
            tile_outline_vertices(world, body_entity, index)?,
        ))
    }

    fn selected_tile_key(
        &self,
        world: &World,
        selected: Option<Entity>,
    ) -> Option<(Entity, usize)> {
        let sel = selected?;

        if let (Ok(tile), Ok(parent)) = (
            world.get::<&SurfaceTile>(sel),
            world.get::<&ParentBody>(sel),
        ) {
            return Some((parent.id, tile.index as usize));
        }

        if let (Ok(landed), Ok(parent)) = (world.get::<&Landed>(sel), world.get::<&ParentBody>(sel))
        {
            return Some((parent.id, landed.tile as usize));
        }

        self.clicked_tile_key.filter(|(body, _)| *body == sel)
    }

    fn render_tile_outlines(&self, world: &World, rig: &CameraRig, app: &App) {
        for (body, index, outline) in [&self.selected_tile, &self.hovered_tile]
            .into_iter()
            .flatten()
        {
            let body_pos = world.get::<&WorldPosition>(*body).unwrap().pos;
            let spin = *world.get::<&Spin>(*body).expect("every body has a spin");
            let to_body = body_pos - rig.world_pos();
            let d = to_body.norm();
            let r = world.get::<&Body>(*body).unwrap().body_radius;
            let tile_dir = spin.to_space(
                world
                    .get::<&TileMap>(*body)
                    .unwrap()
                    .tile_offset(*index as u32, 1.0),
            );

            if tile_dir.dot(&(-to_body / d)) <= r / d {
                continue; // tile faces away from the camera, punish it for its insolence
            }

            let turn = nalgebra_glm::rotation(spin.angle as f32, &Vec3::z());
            app.renderer
                .draw_line_path(outline, rig.origin().transform(body_pos, turn));
        }
    }
}

/// The 16 px reticle, centred on `center`
fn draw_reticle(texture: TextureId, center: Vec2, app: &App) {
    const SIZE: f32 = 16.0;
    app.renderer.draw_texture(
        texture,
        Rectangle::new(center.x - SIZE * 0.5, center.y - SIZE * 0.5, SIZE, SIZE),
        Rectangle::new(0.0, 0.0, SIZE, SIZE),
        vec4(1.0, 1.0, 1.0, 1.0),
    );
}

/// Keep `slot`'s outline buffer matching `want`, only rebuilding it when the tile changes
fn sync_tile_path(
    slot: &mut Option<TileOutline>,
    want: Option<(Entity, usize, Vec<Vec3>)>,
    alpha: f32,
) {
    let same = match (&*slot, &want) {
        (Some((e, i, _)), Some((ne, ni, _))) => e == ne && i == ni,
        (None, None) => true,
        _ => false,
    };
    if same {
        return; // same tile as last frame, keep the buffer we already have
    }

    *slot = want.map(|(e, i, v)| {
        let line_path = LinePath::new(
            &v,
            LineStyle {
                color: vec4(1.0, 1.0, 1.0, alpha),
                width: 5.0,
                fade: LineFade::None,
                depth_test: false,
            },
        );
        (e, i, line_path)
    });
}

/// A closed outline around a tile, just above the body's surface
fn tile_outline_vertices(world: &World, body: Entity, index: usize) -> Option<Vec<Vec3>> {
    let mut q = world.query_one::<(&Body, &TileMap)>(body).ok()?;
    let (b, tile_map) = q.get()?;

    let r = b.body_radius as f32 * 1.002;
    let tri = *tile_map.tris.get(index)? * r;
    Some(vec![tri.v0(), tri.v1(), tri.v2(), tri.v0()])
}
