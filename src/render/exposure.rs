use std::{collections::HashMap, f64::consts::PI};

use hecs::{Entity, World};
use nalgebra_glm::DVec3;

use crate::{
    astro::units::EARTH_RADII_PER_AU,
    render::{
        air::ROCK,
        camera::View,
        exposure,
        scene::{geome_color, is_occluded},
    },
    sim::{
        atmosphere::Atmosphere,
        bodies::{Body, Category},
        geomes::TrueGeomes,
        optics::Optics,
        world_position::WorldPosition,
    },
};

/// the exposure that shows a dark rock world filling the screen in full sun
const BASE: f64 = 2.5;
/// how bright a dark rock world filling the screen in full sun looks on average
const REF: f64 = 0.08;
/// how much of a change in brightness the exposure makes up for
const ADAPT: f64 = 0.5;
/// the exposures that the camera can reach, from the sun in view to the darkest sky
const RANGE: (f64, f64) = (0.05, 2.0e4);

/// how bright the dark sky between the stars is at 1 AU (Leinert et al. 1998)
const SKY: f64 = 3.0e-9;
/// how much of the screen below which a lit body may show brighter than its own exposre
const SMALL: f64 = 1e-3;
/// how many seconds the eye takes to adapt to a brighter view
const TO_BRIGHT_S: f64 = 0.3;
/// how many seconds the eye takes to adapt to a darker view
const TO_DARK_S: f64 = 1.5;
/// how much light a star of magnitude 0 sends
const MAGNITUDE_ZERO: f64 = 1.99e-11;

pub struct Exposure {
    keys: HashMap<Entity, f64>,
    /// the log of the exposure now
    now: f64,
    /// the app time of the last update, in seconds
    last: Option<f64>,
}

impl Exposure {
    pub fn new(world: &World) -> Self {
        Self {
            keys: keys(world),
            now: BASE.ln(),
            last: None,
        }
    }

    /// adapt the exposure for what the camera sees
    pub fn update(&mut self, world: &World, view: &View, seconds: f64) -> f32 {
        let meter = metered(world, &self.keys, view);
        assert!(
            !meter.average.is_nan(),
            "every body that adds light has a sunward side"
        );
        let target = exposure_of(&meter).ln();
        self.now = match self.last {
            None => target, // start off fully adapted
            Some(last) => adapt(self.now, target, seconds - last),
        };
        self.last = Some(seconds);
        self.now.exp() as f32
    }
}

pub fn star_scale(view: &View, height_px: f64) -> f32 {
    let pixel = (2.0 * view.half.1 / height_px).powi(2);
    (PI * MAGNITUDE_ZERO * sun_dimming(view) / pixel) as f32
}

fn exposure_for(brightness: f64) -> f64 {
    (BASE * (REF / brightness).powf(ADAPT)).clamp(RANGE.0, RANGE.1)
}

fn exposure_of(meter: &Meter) -> f64 {
    meter
        .lit
        .iter()
        .fold(exposure_for(meter.average), |exposure, &(share, mean)| {
            exposure.min(exposure_for(mean) * (SMALL / share).max(1.0))
        })
}

fn adapt(now: f64, target: f64, dt: f64) -> f64 {
    let seconds = if target < now { TO_BRIGHT_S } else { TO_DARK_S };
    now + (target - now) * (1.0 - (-dt / seconds).exp())
}

/// get the sun brightness where the camera is
fn sun_dimming(view: &View) -> f64 {
    (view.eye.norm() / EARTH_RADII_PER_AU).powi(2)
}

#[derive(Clone, Copy)]
enum Look {
    Lit(f64),
    Star,
}

struct Disc {
    center: DVec3,
    radius: f64,
    look: Look,
    size: f64,
    /// how many of the points that see the disc see its day side, and how bright they are
    day: (usize, f64),
}

struct Meter {
    average: f64,
    lit: Vec<(f64, f64)>,
}

fn metered(world: &World, keys: &HashMap<Entity, f64>, view: &View) -> Meter {
    // how many points across and up the screen that big discs are checked at
    const GRID: (usize, usize) = (64, 36);
    // how big a disk has to be, in points, to be checked by point
    const RESOLVED: f64 = 4.0;

    let (tan_x, tan_y) = view.half;
    let screen = 4.0 * tan_x * tan_y;

    let mut light = SKY * sun_dimming(view);
    let mut lit = vec![];
    let mut discs = vec![];
    for (entity, (body, place)) in world.query::<(&Body, &WorldPosition)>().iter() {
        let look = match (body.category, keys.get(&entity)) {
            (Category::Star, _) => Look::Star,
            (_, Some(&key)) => Look::Lit(key),
            _ => continue, // skip bodies that aren't in the keys
        };

        let to = place.pos - view.eye;
        let size = body.body_radius / to.norm().max(body.body_radius);
        let tan_size = size / (1.0 - size * size).sqrt();
        // add to discs if this body is big enough to be a disc
        if tan_size * GRID.1 as f64 >= RESOLVED * tan_y {
            discs.push(Disc {
                center: place.pos,
                radius: body.body_radius,
                look,
                size,
                day: (0, 0.0),
            });
            continue;
        }

        let ahead = to.dot(&view.forward);
        let on_screen = ahead > 0.0
            && (to.dot(&view.right) / ahead).abs() <= tan_x
            && (to.dot(&view.up) / ahead).abs() <= tan_y;
        // skip dots that aren't even on screen, or that are occluded
        if !on_screen || is_occluded(world, view.eye, entity, place.pos) {
            continue;
        }

        let share = PI * tan_size * tan_size / screen;
        match look {
            // increment the light by the sun's brightness
            Look::Star => light += sun_brightness(size) * share,

            Look::Lit(key) => {
                let Some(sunward) = (-place.pos).try_normalize(0.0) else {
                    continue; // non-sun at origin, for some reason?! idk skip it
                };
                let cos_phase = sunward.dot(&(-to.normalize())).clamp(-1.0, 1.0);
                let phase = cos_phase.acos();
                let day = share * (1.0 + cos_phase) / 2.0;
                let brightness = key * 2.0 / 3.0 * (phase.sin() + (PI - phase) * cos_phase) / PI;
                // add the light reflected, and push to the lit dots
                light += brightness * share;
                if day > 0.0 {
                    lit.push((day, brightness * share / day));
                }
            }
        }
    }

    // add up all the sun-seeing points on all the discs
    let mut sum = 0.0;
    for row in 0..GRID.1 {
        for col in 0..GRID.0 {
            let x = tan_x * (2.0 * (col as f64 + 0.5) / GRID.0 as f64 - 1.0);
            let y = tan_y * (2.0 * (row as f64 + 0.5) / GRID.1 as f64 - 1.0);
            let dir = (view.forward + x * view.right + y * view.up).normalize();
            let nearest = discs
                .iter_mut()
                .filter_map(|disc| hit(view.eye, dir, disc).map(|t| (t, disc)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((t, disc)) = nearest else {
                continue;
            };
            match disc.look {
                Look::Star => sum += sun_brightness(disc.size),

                Look::Lit(key) => {
                    let at = view.eye + t * dir;
                    let Some(sunward) = (-at).try_normalize(0.0) else {
                        continue;
                    };
                    let brightness = key * ((at - disc.center) / disc.radius).dot(&sunward);
                    if brightness > 0.0 {
                        sum += brightness;
                        disc.day.0 += 1;
                        disc.day.1 += brightness;
                    }
                }
            }
        }
    }

    // convert the points of the discs to dots
    let points = (GRID.0 * GRID.1) as f64;
    lit.extend(
        discs
            .iter()
            .filter(|disc| disc.day.0 > 0)
            .map(|disc| (disc.day.0 as f64 / points, disc.day.1 / disc.day.0 as f64)),
    );

    Meter {
        average: light + sum / points,
        lit,
    }
}

fn sun_brightness(size: f64) -> f64 {
    1.0 / (2.0 * (1.0 - (1.0 - size * size).sqrt()))
}

fn hit(eye: DVec3, dir: DVec3, disc: &Disc) -> Option<f64> {
    let to = disc.center - eye;
    let along = to.dot(&dir);
    let half = (disc.radius * disc.radius - (to.norm_squared() - along * along)).sqrt();
    (half >= 0.0 && along + half >= 0.0).then(|| (along - half).max(0.0))
}

fn keys(world: &World) -> HashMap<Entity, f64> {
    world
        .query::<(&Body, &TrueGeomes, Option<&Atmosphere>)>()
        .iter()
        .filter_map(|(entity, (body, geomes, air))| {
            let ground = ground_albedo(geomes);
            let look = match air {
                Some(air) => {
                    let optics = Optics::of(air, body.surface_gravity());
                    optics.reflectance(optics.floor_under(ground.unwrap_or(ROCK)))
                }
                None => ground?,
            };
            Some((entity, luminance(look)))
        })
        .collect()
}

fn ground_albedo(geomes: &TrueGeomes) -> Option<[f64; 3]> {
    if geomes.0.is_empty() {
        return None;
    }
    let n = geomes.0.len() as f64;
    Some(geomes.0.iter().fold([0.0; 3], |sum, stack| {
        let color = geome_color(*stack);
        std::array::from_fn(|c| sum[c] + (color[c] as f64 / 255.0).powf(2.2) / n)
    }))
}

fn luminance(color: [f64; 3]) -> f64 {
    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
}

#[cfg(test)]
mod tests {
    use nalgebra_glm::vec3;

    use super::*;

    const AU: f64 = EARTH_RADII_PER_AU;
    const SUN_RADIUS: f64 = 109.1;

    fn body(category: Category, body_radius: f64) -> Body {
        Body {
            category,
            body_radius,
            rotation_period_hours: 24.0,
            rotation_0: 0.0,
            atmos_pressure: 0.0,
            temperature: 250.0,
            core_mass_fraction: 0.3,
            volatiles: 0.0,
            crustal_metals: 0.0,
            tidal_heating: 0.0,
            magnetic_field: false,
            density: 3.0,
            mu: 1.0,
        }
    }

    /// Gets a camera at `eye` that looks along `forward`, with a 16 by 9 screen
    fn camera(eye: DVec3, forward: DVec3) -> View {
        let tan_y = (67f64.to_radians() / 2.0).tan();
        let right = forward.cross(&DVec3::z()).normalize();
        View {
            eye,
            forward,
            right,
            up: right.cross(&forward),
            half: (tan_y * 16.0 / 9.0, tan_y),
        }
    }

    /// Makes a world with the sun at the origin and a planet of `key` brightness at `place`
    fn sun_and_planet(place: DVec3, key: f64) -> (World, HashMap<Entity, f64>) {
        let mut world = World::new();
        world.spawn((
            body(Category::Star, SUN_RADIUS),
            WorldPosition {
                pos: DVec3::zeros(),
            },
        ));
        let planet = world.spawn((body(Category::EarthLike, 1.0), WorldPosition { pos: place }));
        (world, HashMap::from([(planet, key)]))
    }

    #[test]
    fn an_empty_dark_sky_opens_the_exposure_wide_enough_for_the_stars() {
        let view = camera(vec3(-AU, 0.0, 0.0), vec3(0.0, 1.0, 0.0));
        let exposure = exposure_of(&metered(&World::new(), &HashMap::new(), &view));
        assert!(exposure > 5000.0);
    }

    #[test]
    fn the_sun_meters_the_same_from_near_or_far_since_its_disc_shrinks_as_fast_as_its_light_spreads(
    ) {
        let sun = |au: f64| {
            let (world, keys) = sun_and_planet(vec3(0.0, AU, 0.0), 0.3);
            let view = camera(vec3(-au * AU, 0.0, 0.0), vec3(1.0, 0.0, 0.0));
            metered(&world, &keys, &view).average - SKY * au * au
        };
        assert!((sun(1.0) / sun(10.0) - 1.0).abs() < 0.01);
        assert!(exposure_for(sun(1.0)) < 1.0);
    }

    #[test]
    fn a_planet_that_fills_the_screen_in_full_sun_meters_close_to_its_own_brightness() {
        let place = vec3(-AU, 0.0, 0.0);
        let (world, keys) = sun_and_planet(place, 0.3);
        // between the planet and the sun, looking back at its day side
        let view = camera(place + vec3(1.3, 0.0, 0.0), vec3(-1.0, 0.0, 0.0));
        assert!((0.2..0.3).contains(&metered(&world, &keys, &view).average));
    }

    #[test]
    fn a_small_planet_meters_by_its_share_of_the_screen() {
        let place = vec3(-AU, 0.0, 0.0);
        let (world, keys) = sun_and_planet(place, 0.3);
        let view = camera(place + vec3(1000.0, 0.0, 0.0), vec3(-1.0, 0.0, 0.0));
        let tan_size = (1.0f64 / 1000.0).asin().tan();
        let share = PI * tan_size * tan_size / (4.0 * view.half.0 * view.half.1);
        let metered = metered(&world, &keys, &view).average - SKY;
        assert!((metered / (0.3 * 2.0 / 3.0 * share) - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_planet_in_front_of_the_sun_hides_its_glare() {
        let place = vec3(-AU, 0.0, 0.0);
        let (world, keys) = sun_and_planet(place, 0.3);
        // on the night side, close enough that the planet covers the sun
        let view = camera(place - vec3(100.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0));
        assert!(exposure_of(&metered(&world, &keys, &view)) > 1000.0);
    }

    #[test]
    fn a_planet_framed_small_keeps_the_exposure_that_shows_its_colours() {
        let place = vec3(-AU, 0.0, 0.0);
        let (world, keys) = sun_and_planet(place, 0.3);
        // a hundredth of the screen, in full sun
        let view = camera(place + vec3(10.0, 0.0, 0.0), vec3(-1.0, 0.0, 0.0));
        let meter = metered(&world, &keys, &view);
        let own = exposure_for(0.3 * 2.0 / 3.0);
        assert!(exposure_for(meter.average) > 5.0 * own);
        assert!((exposure_of(&meter) / own - 1.0).abs() < 0.1);
    }

    #[test]
    fn a_far_planet_shrinks_to_a_dot_and_lets_the_stars_through() {
        let place = vec3(-AU, 0.0, 0.0);
        let (world, keys) = sun_and_planet(place, 0.3);
        // still on the sunward side, with the sun behind the camera
        let view = camera(place + vec3(1e4, 0.0, 0.0), vec3(-1.0, 0.0, 0.0));
        assert!(exposure_of(&metered(&world, &keys, &view)) > 1000.0);
    }

    #[test]
    fn the_eye_adapts_to_a_brighter_view_faster_than_to_a_darker_one() {
        let brighter = adapt(0.0, -1.0, 0.5);
        let darker = adapt(0.0, 1.0, 0.5);
        assert!(-brighter > 2.0 * darker);
    }
}
