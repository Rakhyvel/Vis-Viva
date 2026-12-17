use std::f64::consts::PI;

use apricot::{
    app::App,
    camera::{floating_origin::FloatingOrigin, Camera, ProjectionKind},
    geometry::ray::Ray,
    input::MouseButton,
};
use hecs::{Entity, World};
use nalgebra_glm::{vec3, vec4, DVec3, Vec2};

use crate::{
    render::markers::MARKER_RADIUS,
    sim::{
        bodies::{Body, SurfaceTile},
        hierarchy::{Landed, ParentBody},
        world_position::WorldPosition,
    },
};

const FOV_RAD: f64 = 67.0 * PI / 180.0;
const SMALLEST_FRAMED_PX: f32 = MARKER_RADIUS * 1.5;

// how much a swoosh pulls back on a long hop
const SWOOSH_RHO: f64 = 1.0;
const SWOOSH_SPEED: f64 = 4.0;
const SWOOSH_MIN_S: f64 = 0.5;
const SWOOSH_MAX_S: f64 = 2.0;

/// where the camera is and which way it looks
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub eye: DVec3,
    pub forward: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    /// tangent of half the view angle, across and up
    pub half: (f64, f64),
}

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
    prev_distance: f64,
    goal_distance: Option<f64>,

    /// Where the camera is looking
    focus: DVec3,
    /// Where the focus was when the selection last changed.
    prev_offset: DVec3,
    view_focus: DVec3,
    /// App time the selection last changed
    transition_start: f64,
    swoosh_seconds: f64,
}

impl CameraRig {
    pub fn new() -> Self {
        Self {
            inner: Camera::new(
                vec3(0., 0.0, 0.0),
                vec3(-1.0, -1.0, -1.0), // toward the world origin, until the first update
                vec3(0.0, 0.0, 1.0),
                ProjectionKind::Perspective {
                    fov_rad: FOV_RAD as f32,
                    near: 0.01,
                    far: 10000000.0,
                },
            ),
            origin: FloatingOrigin::new(vec3(1.0, 1.0, 1.0)),
            phi: 2.5,
            theta: -PI / 4.0,
            distance: 64.0,
            prev_distance: 64.0,
            goal_distance: None,
            focus: vec3(0.0, 0.0, 0.0),
            prev_offset: vec3(0.0, 0.0, 0.0),
            view_focus: vec3(0.0, 0.0, 0.0),
            transition_start: f64::NEG_INFINITY,
            swoosh_seconds: 1.0,
        }
    }

    /// Follow `target`, swooshing over 1s whenever the selection changes
    pub fn update(
        &mut self,
        target: Option<DVec3>,
        framing: Option<f64>,
        selection_changed_at: f64,
        app: &App,
    ) {
        if selection_changed_at != self.transition_start {
            let goal = framing.unwrap_or(self.distance);
            // keep the offset in case the sim is going and the goal is moving
            self.prev_offset = self.view_focus - target.unwrap_or(self.focus);
            self.swoosh_seconds = (swoosh_length(self.distance, goal, self.prev_offset.norm())
                / SWOOSH_SPEED)
                .clamp(SWOOSH_MIN_S, SWOOSH_MAX_S);
            self.prev_distance = self.distance;
            self.goal_distance = Some(goal);
            self.transition_start = selection_changed_at
        }
        if let Some(target) = target {
            self.focus = target
        }

        let elapsed = app.seconds as f64 - self.transition_start;
        let t = ease_in_out((elapsed / self.swoosh_seconds).min(1.0));
        let (offset, distance) = match self.goal_distance {
            Some(goal) => swoosh(
                self.focus + self.prev_offset,
                self.prev_distance,
                self.focus,
                goal,
                t,
            ),
            None => (self.focus, self.distance),
        };
        self.distance = distance;
        if t >= 1.0 {
            self.goal_distance = None; // player can scroll
        }
        self.view_focus = offset;

        let rot = nalgebra_glm::rotate_y(
            &nalgebra_glm::rotate_z(&nalgebra_glm::one(), self.phi),
            self.theta,
        );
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
        app_seconds - self.transition_start < self.swoosh_seconds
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

    pub fn view(&self, aspect: f64) -> View {
        let forward = (self.view_focus - self.origin.pos).normalize();
        let right = forward.cross(&DVec3::z()).normalize();
        let tan_up = (FOV_RAD / 2.0).tan();
        View {
            eye: self.origin.pos,
            forward,
            right,
            up: right.cross(&forward),
            half: (tan_up * aspect, tan_up),
        }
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

#[derive(Debug, Clone, Copy)]
pub struct BodyScale {
    smallest: f64,
    biggest: f64,
}

impl BodyScale {
    pub fn of(world: &World) -> Self {
        let (smallest, biggest) = world
            .query::<&Body>()
            .iter()
            // skip the sun, would just throw things off
            // .filter(|(_, body)| body.category != Category::Star)
            .fold((f64::INFINITY, 0.0f64), |(lo, hi), (_, body)| {
                (lo.min(body.body_radius), hi.max(body.body_radius))
            });
        Self { smallest, biggest }
    }

    pub fn framed_px(&self, radius: f64, biggest_px: f32) -> f32 {
        if !(self.biggest > self.smallest) {
            return biggest_px;
        }
        let t =
            ((radius / self.smallest).ln() / (self.biggest / self.smallest).ln()).clamp(0.0, 1.0);
        SMALLEST_FRAMED_PX + (biggest_px - SMALLEST_FRAMED_PX) * t as f32
    }
}

pub fn framing_distance(radius: f64, px: f32, view_height: f32) -> f64 {
    let edge_angle = (px as f64 / (view_height as f64 / 2.0) * (FOV_RAD / 2.0).tan()).atan();
    radius / edge_angle.sin()
}

/// Cubic easing out function for animations
fn ease_in_out(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// get the focus and the camera distance part of the way through a swoosh
/// from van Wijk & Nuij, "Smooth and efficient zooming and panning"
fn swoosh(from: DVec3, from_distance: f64, to: DVec3, to_distance: f64, t: f64) -> (DVec3, f64) {
    if t >= 1.0 {
        return (to, to_distance);
    }

    let per_distance = 2.0 * (FOV_RAD / 2.0).tan();
    let (w0, w1) = (from_distance * per_distance, to_distance * per_distance);
    let d = (to - from).norm();
    let rho2 = SWOOSH_RHO * SWOOSH_RHO;

    let (u, w) = if d < 1e-6 * w0.min(w1) {
        // Only the zoom changes, so it eases on a log scale
        (t, w0 * (w1 / w0).powf(t))
    } else {
        let (r0, r1) = path_ends(w0, w1, d);
        let s = t * (r1 - r0) / SWOOSH_RHO;
        let u = w0 / (rho2 * d) * (r0.cosh() * (SWOOSH_RHO * s + r0).tanh() - r0.sinh());
        let w = w0 * r0.cosh() / (SWOOSH_RHO * s + r0).cosh();
        (u, w)
    };
    (from + u * (to - from), w / per_distance)
}

/// where a swoosh path starts and ends on its curve, from van Wijk and Nuij
fn path_ends(w0: f64, w1: f64, hop: f64) -> (f64, f64) {
    let rho2 = SWOOSH_RHO * SWOOSH_RHO;
    let b0 = (w1 * w1 - w0 * w0 + rho2 * rho2 * hop * hop) / (2.0 * w0 * rho2 * hop);
    let b1 = (w1 * w1 - w0 * w0 - rho2 * rho2 * hop * hop) / (2.0 * w1 * rho2 * hop);
    (-b0.asinh(), -b1.asinh())
}

/// the length of a swoosh path, which grows with how far it goes and how much it zooms
fn swoosh_length(from_distance: f64, to_distance: f64, hop: f64) -> f64 {
    if hop < 1e-6 * from_distance.min(to_distance) {
        return (to_distance / from_distance).ln().abs() / SWOOSH_RHO;
    }
    let per_distance = 2.0 * (FOV_RAD / 2.0).tan();
    let (r0, r1) = path_ends(
        from_distance * per_distance,
        to_distance * per_distance,
        hop,
    );
    (r1 - r0) / SWOOSH_RHO
}
