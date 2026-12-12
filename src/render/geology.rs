use std::f32::consts::PI;

use apricot::{
    error::Error,
    model_set::Model,
    opengl::DrawOptions,
    render::{
        assets::{ProgramId, TextureId},
        RenderContext,
    },
};
use hecs::{Entity, World};

use crate::sim::{
    classifier::{Knowledge, KnownGeomes},
    geomes::{CrustGeome, Geome, Layer, MantleGeome, SurfaceGeome},
};

/// The most stripes a tile can have
const MAX_STRIPES: usize = 4;
/// The color of the no-geomes stripes
pub const OTHER: [u8; 3] = [0x76, 0x76, 0x76];
/// The colors for a hidden layer the sensor can't see
pub const HIDDEN: [[u8; 3]; 2] = [[0x44, 0x44, 0x44], [0x1a, 0x1a, 0x1a]];
/// The color of the stripes of geomes other than the isolated one
pub const FADED: [u8; 3] = [0x2a, 0x2a, 0x2a];

/// The texture unit for the stripes
const STRIPE_UNIT: u32 = 2;

/// What the overlay shows on one body
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeologyTarget {
    pub body: Entity,
    pub layer: Layer,
    /// The one geome that keeps its color, or None to color every geome
    pub isolated: Option<Geome>,
}

/// Get the color of a stripe of `geome`, where no geome means the share of the geomes that get no stripe
fn stripe_color(geome: Option<Geome>, isolated: Option<Geome>) -> [u8; 3] {
    match (geome, isolated) {
        // The unnamed share might hold the isolated geome, so it doesn't fade
        (None, _) => OTHER,
        (Some(g), Some(i)) if g != i => FADED,
        (Some(g), _) => overlay_color(g),
    }
}

/// Get the overlay color of `geome`
pub fn overlay_color(geome: Geome) -> [u8; 3] {
    // Every pair of these five stays easy to tell apart
    // Idk what we're gonna do if we ever add more geomes tbh
    const BLUE: [u8; 3] = [0x33, 0x8c, 0xed];
    const ORANGE: [u8; 3] = [0xe7, 0x66, 0x24];
    const AQUA: [u8; 3] = [0x00, 0xa8, 0x88];
    const ICE: [u8; 3] = [0xb3, 0xd4, 0xff];
    const SAND: [u8; 3] = [0xeb, 0xe3, 0x77];
    match geome {
        Geome::Surface(None) => AQUA,
        Geome::Surface(Some(SurfaceGeome::WaterIce)) => ICE,
        Geome::Surface(Some(SurfaceGeome::Regolith)) => ORANGE,
        Geome::Surface(Some(SurfaceGeome::ImpactEjecta)) => SAND,
        Geome::Crust(CrustGeome::Ice) => ICE,
        Geome::Crust(CrustGeome::Mafic) => ORANGE,
        Geome::Crust(CrustGeome::Basaltic) => BLUE,
        Geome::Crust(CrustGeome::Anorthositic) => SAND,
        Geome::Crust(CrustGeome::Silicate) => AQUA,
        Geome::Mantle(MantleGeome::Rock) => SAND,
        Geome::Mantle(MantleGeome::Ocean) => BLUE,
        Geome::Mantle(MantleGeome::Iron) => ORANGE,
    }
}

/// Get the stripe texels of every tile, with one row for each stripe and the width of the stripe in alpha
fn stripe_texels(knowledge: &[Knowledge], isolated: Option<Geome>) -> Vec<u8> {
    let tiles = knowledge.len();
    let mut bytes = vec![0; tiles * MAX_STRIPES * 4];
    for (tile, layer) in knowledge.iter().enumerate() {
        let stripes: Vec<([u8; 3], f64)> = match layer {
            Knowledge::Unmapped => vec![],
            Knowledge::Hidden => HIDDEN.iter().map(|&color| (color, 0.5)).collect(),
            Knowledge::Stripes(stripes) => stripes
                .iter()
                .map(|stripe| (stripe_color(stripe.geome, isolated), stripe.width))
                .collect(),
        };
        for (row, (color, width)) in stripes.into_iter().enumerate() {
            let i = (row * tiles + tile) * 4;
            bytes[i..i + 3].copy_from_slice(&color);
            bytes[i + 3] = (width * 255.0).round() as u8;
        }
    }
    bytes
}

/// Get the length of one repeat of the stripes, on a unit sphere cut into `tiles` tiles
fn stripe_period(tiles: usize) -> f32 {
    // how many repeats of the stripes cross one tile
    const REPEATS_PER_TILE: f32 = 3.0;
    // The side of an equal triangle with the area of one tile
    let side = (16.0 * PI / (tiles as f32 * 3f32.sqrt())).sqrt();
    side / REPEATS_PER_TILE
}

/// Draws what the sensors know about one layer of a body as stripes over its tiles
pub struct GeologyOverlay {
    program: ProgramId,
    texture: TextureId,
    period: f32,
    /// The body that the stripes show, if any
    body: Option<Entity>,
}

impl GeologyOverlay {
    pub fn new(renderer: &RenderContext) -> Result<Self, Error> {
        Ok(Self {
            program: renderer.add_program_from_source(
                include_str!("shaders/geology.vert"),
                include_str!("shaders/geology.frag"),
                Some("geology"),
            )?,
            texture: renderer.create_texture_rgba(1, MAX_STRIPES as u32, &[0; MAX_STRIPES * 4]),
            period: 1.0,
            body: None,
        })
    }

    /// Get the body that the stripes show, if any
    pub fn body(&self) -> Option<Entity> {
        self.body
    }

    /// Re-paint the stripes texture
    pub fn sync(&mut self, world: &World, target: Option<GeologyTarget>, renderer: &RenderContext) {
        self.body = target.map(|target| target.body);
        let Some(GeologyTarget {
            body,
            layer,
            isolated,
        }) = target
        else {
            return;
        };
        let known = world
            .get::<&KnownGeomes>(body)
            .expect("every body has KnownGeomes");
        let tiles: Vec<Knowledge> = known.layer(layer).cloned().collect();
        renderer.update_texture_rgba(
            self.texture,
            tiles.len() as u32,
            MAX_STRIPES as u32,
            &stripe_texels(&tiles, isolated),
        );
        self.period = stripe_period(tiles.len());
    }

    /// Make the GPU call to draw the stripes onto the body
    pub fn draw(&self, renderer: &RenderContext, model: &Model) {
        renderer
            .uniform(self.program, "u_stripes")
            .set_i32(STRIPE_UNIT as i32);
        renderer
            .uniform(self.program, "u_period")
            .set_f32(self.period);
        renderer.bind_texture_unit(STRIPE_UNIT, self.texture);
        let options = DrawOptions {
            // pull the stripes in front of the body
            depth_bias: Some((-1.0, -1.0)),
            ..Default::default()
        };
        renderer.draw_mesh_with_program(self.program, model.mesh, model.transform, &options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::classifier::Stripe;

    fn texel(bytes: &[u8], tiles: usize, tile: usize, row: usize) -> [u8; 4] {
        let i = (row * tiles + tile) * 4;
        bytes[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn each_stripe_of_a_tile_goes_in_its_own_row_with_its_width_in_alpha() {
        let mafic = Geome::Crust(CrustGeome::Mafic);
        let knowledge = [
            Knowledge::Unmapped,
            Knowledge::Stripes(vec![
                Stripe {
                    geome: Some(mafic),
                    width: 0.75,
                },
                Stripe {
                    geome: None,
                    width: 0.25,
                },
            ]),
        ];
        let bytes = stripe_texels(&knowledge, None);
        assert_eq!(texel(&bytes, 2, 0, 0)[3], 0);
        let [r, g, b, a] = texel(&bytes, 2, 1, 0);
        assert_eq!(([r, g, b], a), (overlay_color(mafic), 191));
        assert_eq!(texel(&bytes, 2, 1, 1), [OTHER[0], OTHER[1], OTHER[2], 64]);
        assert_eq!(texel(&bytes, 2, 1, 2)[3], 0);
    }

    #[test]
    fn a_hidden_layer_is_a_hatch_of_two_greys() {
        let bytes = stripe_texels(&[Knowledge::Hidden], None);
        assert_eq!(texel(&bytes, 1, 0, 0)[..3], HIDDEN[0]);
        assert_eq!(texel(&bytes, 1, 0, 1)[..3], HIDDEN[1]);
    }

    #[test]
    fn no_two_geomes_of_one_layer_share_a_color() {
        let layers: [Vec<Geome>; 3] = [
            std::iter::once(None)
                .chain(SurfaceGeome::ALL.map(Some))
                .map(Geome::Surface)
                .collect(),
            CrustGeome::ALL.map(Geome::Crust).to_vec(),
            MantleGeome::ALL.map(Geome::Mantle).to_vec(),
        ];
        for geomes in layers {
            for (i, a) in geomes.iter().enumerate() {
                for b in &geomes[i + 1..] {
                    assert_ne!(overlay_color(*a), overlay_color(*b), "{a:?} and {b:?}");
                }
            }
        }
    }

    #[test]
    fn isolating_a_geome_fades_the_other_named_stripes_but_not_the_unnamed_share() {
        let mafic = Geome::Crust(CrustGeome::Mafic);
        let basaltic = Geome::Crust(CrustGeome::Basaltic);
        let knowledge = [Knowledge::Stripes(vec![
            Stripe {
                geome: Some(mafic),
                width: 0.5,
            },
            Stripe {
                geome: Some(basaltic),
                width: 0.25,
            },
            Stripe {
                geome: None,
                width: 0.25,
            },
        ])];
        let bytes = stripe_texels(&knowledge, Some(basaltic));
        assert_eq!(texel(&bytes, 1, 0, 0)[..3], FADED);
        assert_eq!(texel(&bytes, 1, 0, 1)[..3], overlay_color(basaltic));
        assert_eq!(texel(&bytes, 1, 0, 2)[..3], OTHER);
    }
}
