use std::f64::consts::PI;

use apricot::{
    app::App,
    camera::{floating_origin::FloatingOrigin, Camera, ProjectionKind},
    geometry::ray::Ray,
    input::MouseButton,
};
use hecs::{Entity, World};
use nalgebra_glm::{vec3, vec4, DVec3, Vec2};

use crate::sim::{
    bodies::SurfaceTile,
    hierarchy::{Landed, ParentBody},
    world_position::WorldPosition,
};

pub struct CameraRig {
    /// Lower precision camera to delegate to
    inner: Camera,
    origin: FloatingOrigin,
    /// Side-side view angle
    theta: f64,
    /// Up-down view angle
    phi: f64,
    /// How far the camera sits from the focus point
    distance: f64,

    /// Where the camera is looking
    focus: DVec3,
    /// Where the focus was when the selection last changed.
    prev_focus: DVec3,
    /// App time the selection last changed
    transition_start: f64,
}

impl CameraRig {
    pub fn new() -> Self {
        Self {
            inner: Camera::new(
                vec3(0., 0.0, 0.0),
                vec3(-1.0, -1.0, -1.0), // toward the world origin, until the first update
                vec3(0.0, 0.0, 1.0),
                ProjectionKind::Perspective {
                    fov_rad: 67.0f32.to_radians(),
                    near: 0.01,
                    far: 10000000.0,
                },
            ),
            origin: FloatingOrigin::new(vec3(1.0, 1.0, 1.0)),
            phi: 2.5,
            theta: -PI / 4.0,
            distance: 64.0,
            focus: vec3(0.0, 0.0, 0.0),
            prev_focus: vec3(0.0, 0.0, 0.0),
            transition_start: f64::NEG_INFINITY,
        }
    }

    /// Follow `target`, swooshing over 1s whenever the selection changes
    pub fn update(&mut self, target: Option<DVec3>, selection_changed_at: f64, app: &App) {
        if selection_changed_at != self.transition_start {
            self.prev_focus = self.focus;
            self.transition_start = selection_changed_at
        }
        if let Some(target) = target {
            self.focus = target
        }

        let rot = nalgebra_glm::rotate_y(
            &nalgebra_glm::rotate_z(&nalgebra_glm::one(), self.phi),
            self.theta,
        );
        let t = cubic_ease_in_out((app.seconds as f64 - self.transition_start).min(1.0));
        let offset = (1.0 - t) * self.prev_focus + t * self.focus;
        self.origin.pos = (rot * vec4(self.distance, 0., 0., 0.)).xyz() + offset;
        self.inner.set_lookat(self.origin.relative(offset));
    }

    /// Drag to swivel, scroll to zoom
    pub fn orbit_controls(&mut self, app: &App, body_radius: f64) {
        let altitude = self.distance - body_radius;

        let min_distance: f64 = 0.12 + body_radius;
        let max_distance: f64 = 1e6 + body_radius;

        let control_speed = 0.0005 * (altitude - min_distance).clamp(4.0, 10.0);
        if app.input.mouse_dragging(MouseButton::Left) {
            self.phi -= control_speed * (app.input.mouse_vel.x as f64);
            self.theta = (self.theta - control_speed * (app.input.mouse_vel.y as f64))
                .max(control_speed - PI / 2.0)
                .min(PI / 2.0 - control_speed);
        }

        if !app.input.is_wheel_consumed() {
            app.input.consume_wheel();
            let zoom_factor = 0.95f64.powf(app.input.mouse_wheel as f64);
            self.distance = (self.distance * zoom_factor).clamp(min_distance, max_distance);
        }
    }

    pub fn is_animating(&self, app_seconds: f64) -> bool {
        app_seconds - self.transition_start < 1.0
    }

    pub fn camera(&self) -> &Camera {
        &self.inner
    }

    pub fn origin(&self) -> FloatingOrigin {
        self.origin
    }

    /// Where the camera is in world space
    pub fn world_pos(&self) -> DVec3 {
        self.origin.pos
    }

    pub fn mouse_ray(&self, app: &App) -> Ray {
        self.inner
            .screen_ray(app.input.mouse_pos, app.renderer.viewport())
    }

    /// Converts `world_pos` to screen-space, or None if it'd be behind the camera
    pub fn world_to_screen(&self, world_pos: DVec3, app: &App) -> Option<Vec2> {
        self.inner
            .world_to_screen(self.origin.relative(world_pos), app.renderer.viewport())
    }

    /// Converts a world-space `radius` at `world_pos` to how big it'd be on-screen, in pixels
    pub fn apparent_radius_px(&self, radius: f64, world_pos: DVec3, app: &App) -> f32 {
        self.inner.projected_radius_px(
            self.origin.relative(world_pos),
            radius as f32,
            app.renderer.viewport(),
        )
    }
}

pub fn focus_point(world: &World, selected: Option<Entity>) -> Option<DVec3> {
    let focus = camera_target(world, selected?);
    world
        .get::<&WorldPosition>(focus)
        .ok()
        .map(|world_pos| world_pos.pos)
}

pub fn camera_target(world: &World, selected: Entity) -> Entity {
    // landed things keep the camera on the planet, so it doesn't swing wildly as the planet turns
    // TODO: OR! parent body rotating reference frame camera!
    let on_ground =
        world.get::<&SurfaceTile>(selected).is_ok() || world.get::<&Landed>(selected).is_ok();
    if on_ground {
        world
            .get::<&ParentBody>(selected)
            .expect("things on the ground have a parent body")
            .id
    } else {
        selected
    }
}

/// Cubic easing out function for animations
fn cubic_ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powf(3.0) / 2.0
    }
}
