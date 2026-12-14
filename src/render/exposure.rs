use std::collections::HashMap;

use hecs::{Entity, World};

use crate::{
    render::{air::ROCK, scene::geome_color},
    sim::{atmosphere::Atmosphere, bodies::Body, geomes::TrueGeomes, optics::Optics},
};

const BASE: f64 = 2.5;
const REF_KEY: f64 = 0.12;
const ADAPT: f64 = 0.5;
const RANGE: (f64, f64) = (0.5, 5.0);

pub struct Exposure {
    keys: HashMap<Entity, f64>,
    from: f64,
    to: f64,
    now: f64,
    changed_at: Option<f64>,
}

impl Exposure {
    pub fn new(world: &World) -> Self {
        Self::with_keys(keys(world))
    }

    fn with_keys(keys: HashMap<Entity, f64>) -> Self {
        let start = BASE.ln();
        Self {
            keys,
            from: start,
            to: start,
            now: start,
            changed_at: None,
        }
    }

    pub fn update(&mut self, focus: Option<Entity>, changed_at: f64, progress: f64) -> f32 {
        if self.changed_at != Some(changed_at) {
            self.changed_at = Some(changed_at);
            self.from = self.now;
            // a body with no brightness keeps the exposure as it is
            if let Some(&key) = focus.and_then(|body| self.keys.get(&body)) {
                self.to = exposure_for(key).ln();
            }
        }
        self.now = self.from + (self.to - self.from) * progress;
        self.now.exp() as f32
    }
}

fn exposure_for(key: f64) -> f64 {
    (BASE * (REF_KEY / key).powf(ADAPT)).clamp(RANGE.0, RANGE.1)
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
