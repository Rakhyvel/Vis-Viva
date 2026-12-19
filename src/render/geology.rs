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

/// The smallest chance that gets a stripe of its own
const FLOOR: f64 = 0.05;
/// The most geomes that one tile names with a stripe each
const MOST: usize = 3;
/// The largest difference between two chances that counts as a tie
const TIE: f64 = 1e-9;
/// The most stripes a tile can have, which is the named geomes and one stripe for the rest
const MAX_STRIPES: usize = MOST + 1;
/// The color of the no-geomes stripes
pub const OTHER: [u8; 3] = [0x76, 0x76, 0x76];
/// The colors of the hatch on a layer that the readings say nothing about
pub const UNKNOWN: [[u8; 3]; 2] = [[0x44, 0x44, 0x44], [0x1a, 0x1a, 0x1a]];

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

#[derive(Debug, Clone, Copy, PartialEq)]
struct Stripe {
    geome: Option<Geome>,
    width: f64,
}

/// Get the stripes given the geome chances
fn stripes(chances: &[(Geome, f64)]) -> Vec<Stripe> {
    // Sort the geomes from likeliest to least likely
    let mut geomes = chances.to_vec();
    geomes.sort_by(|a, b| b.1.total_cmp(&a.1));

    // Name the likeliest geomes, stopping at MOST or at the first one below FLOOR
    let mut named = geomes
        .iter()
        .take(MOST)
        .take_while(|(_, p)| *p >= FLOOR)
        .count();

    // A geome that ties with a geome left out is left out too
    while named > 0
        && geomes
            .get(named)
            .is_some_and(|next| geomes[named - 1].1 - next.1 < TIE)
    {
        named -= 1;
    }

    // Give each named geome a stripe, and the rest one grey stripe if it is wide enough to see
    let shown: f64 = geomes[..named].iter().map(|(_, p)| p).sum();
    let other = 1.0 - shown;
    let mut out: Vec<Stripe> = geomes[..named]
        .iter()
        .map(|&(geome, p)| Stripe {
            geome: Some(geome),
            width: if other < FLOOR { p / shown } else { p },
        })
        .collect();
    if other >= FLOOR {
        out.push(Stripe {
            geome: None,
            width: other,
        });
    }
    out
}

pub struct Composition {
    pub geomes: Vec<(Geome, f64, f64)>,
    pub other: f64,
    pub unknown: f64,
    pub unmapped: f64,
}

/// Get how much of the body each color of the overlay covers on `layer`
pub fn composition(known: &KnownGeomes, layer: Layer) -> Composition {
    let share = 1.0 / known.0.len().max(1) as f64;
    let mut out = Composition {
        geomes: layer.geomes().into_iter().map(|g| (g, 0.0, 0.0)).collect(),
        other: 0.0,
        unknown: 0.0,
        unmapped: 0.0,
    };

    // hey yeah a frickin' BIRD called and it wants its nest back
    for tile in known.layer(layer) {
        let chances = match tile {
            Knowledge::Unmapped => {
                out.unmapped += share;
                continue;
            }
            Knowledge::Unknown => {
                out.unknown += share;
                continue;
            }
            Knowledge::Chances(chances) => chances,
        };
        let stripes = stripes(chances);
        let alone = stripes.len() == 1;
        for stripe in stripes {
            let Some(geome) = stripe.geome else {
                out.other += stripe.width * share;
                continue;
            };
            let (_, solid, shared) = out
                .geomes
                .iter_mut()
                .find(|(g, _, _)| *g == geome)
                .expect("stripes only name geomes of their own layer");
            if alone {
                *solid += share;
            } else {
                *shared += stripe.width * share;
            }
        }
    }
    out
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
            Knowledge::Unknown => UNKNOWN.iter().map(|&color| (color, 0.5)).collect(),
            Knowledge::Chances(chances) => stripes(chances)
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

    const MAFIC: Geome = Geome::Crust(CrustGeome::Mafic);
    const BASALTIC: Geome = Geome::Crust(CrustGeome::Basaltic);
    const ICE: Geome = Geome::Crust(CrustGeome::Ice);
    const SILICATE: Geome = Geome::Crust(CrustGeome::Silicate);
    const ANORTHOSITIC: Geome = Geome::Crust(CrustGeome::Anorthositic);

    fn texel(bytes: &[u8], tiles: usize, tile: usize, row: usize) -> [u8; 4] {
        let i = (row * tiles + tile) * 4;
        bytes[i..i + 4].try_into().unwrap()
    }

    /// Gives chances where mafic has three quarters, and the other four crusts tie for the rest
    fn mostly_mafic() -> Vec<(Geome, f64)> {
        vec![
            (MAFIC, 0.75),
            (BASALTIC, 0.0625),
            (ICE, 0.0625),
            (SILICATE, 0.0625),
            (ANORTHOSITIC, 0.0625),
        ]
    }

    #[test]
    fn each_stripe_of_a_tile_goes_in_its_own_row_with_its_width_in_alpha() {
        let knowledge = [Knowledge::Unmapped, Knowledge::Chances(mostly_mafic())];
        let bytes = stripe_texels(&knowledge, None);
        assert_eq!(texel(&bytes, 2, 0, 0)[3], 0);
        let [r, g, b, a] = texel(&bytes, 2, 1, 0);
        assert_eq!(([r, g, b], a), (overlay_color(MAFIC), 191));
        assert_eq!(texel(&bytes, 2, 1, 1), [OTHER[0], OTHER[1], OTHER[2], 64]);
        assert_eq!(texel(&bytes, 2, 1, 2)[3], 0);
    }

    #[test]
    fn an_unknown_layer_is_a_hatch_of_two_greys() {
        let bytes = stripe_texels(&[Knowledge::Unknown], None);
        assert_eq!(texel(&bytes, 1, 0, 0)[..3], UNKNOWN[0]);
        assert_eq!(texel(&bytes, 1, 0, 1)[..3], UNKNOWN[1]);
    }

    #[test]
    fn geomes_that_tie_with_a_geome_left_out_are_left_out_too() {
        assert_eq!(
            stripes(&mostly_mafic()),
            [
                Stripe {
                    geome: Some(MAFIC),
                    width: 0.75,
                },
                Stripe {
                    geome: None,
                    width: 0.25,
                },
            ]
        );
    }

    #[test]
    fn a_geome_with_almost_every_chance_fills_the_tile() {
        let chances = [(MAFIC, 0.98), (BASALTIC, 0.02)];
        assert_eq!(
            stripes(&chances),
            [Stripe {
                geome: Some(MAFIC),
                width: 1.0,
            }]
        );
    }

    #[test]
    fn geomes_too_unlikely_for_a_stripe_share_one_grey_stripe() {
        let chances = [
            (MAFIC, 0.7),
            (BASALTIC, 0.2),
            (ICE, 0.04),
            (SILICATE, 0.03),
            (ANORTHOSITIC, 0.03),
        ];
        let out = stripes(&chances);
        let geomes: Vec<Option<Geome>> = out.iter().map(|stripe| stripe.geome).collect();
        assert_eq!(geomes, [Some(MAFIC), Some(BASALTIC), None]);
        assert!((out[2].width - 0.1).abs() < 1e-9);
    }

    #[test]
    fn the_legend_counts_a_tile_with_one_stripe_as_solid_and_splits_a_shared_tile() {
        let known = KnownGeomes(vec![
            [
                Knowledge::Unmapped,
                Knowledge::Chances(vec![(MAFIC, 1.0)]),
                Knowledge::Unknown,
            ],
            [
                Knowledge::Unmapped,
                Knowledge::Chances(mostly_mafic()),
                Knowledge::Unknown,
            ],
        ]);
        let parts = composition(&known, Layer::Crust);
        let (_, solid, shared) = parts.geomes.iter().find(|(g, _, _)| *g == MAFIC).unwrap();
        assert_eq!((*solid, *shared), (0.5, 0.375));
        assert_eq!(parts.other, 0.125);
        assert_eq!(composition(&known, Layer::Mantle).unknown, 1.0);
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
        let chances = vec![
            (MAFIC, 0.5),
            (BASALTIC, 0.25),
            (ICE, 0.125),
            (SILICATE, 0.125),
        ];
        let bytes = stripe_texels(&[Knowledge::Chances(chances)], Some(BASALTIC));
        assert_eq!(texel(&bytes, 1, 0, 0)[..3], FADED);
        assert_eq!(texel(&bytes, 1, 0, 1)[..3], overlay_color(BASALTIC));
        assert_eq!(texel(&bytes, 1, 0, 2)[..3], OTHER);
    }
}
