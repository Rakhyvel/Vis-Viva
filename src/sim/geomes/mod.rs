use std::sync::LazyLock;

use crate::sim::minerals::{GeomeRecipe, Spectrum};

pub mod placement;
pub mod recipes;

// TODO:
// - Sulfur volatiles
// - methane volatiles (and seas?!)
// - tholin regolith
// - carbon dioxide ice
// - liquid water seas? lava seas?
/// Loose, often not-dense stuff on the surface of the body
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceGeome {
    WaterIce,
    Regolith, // silicate dust
    ImpactEjecta,
}

// TODO:
// - ultramafic (for Nickel and platinum group metals)
// - pegmatitic (lithium! REEs, beryllium, tantalum/niobium)
// - carbonatic (REEs, phosphorus/apatite, niobium, exotic carbonates)
// - clay
// - metallic
/// What makes up the outer crust of the body, gives the bulk structural materials
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrustGeome {
    Ice,
    Mafic,
    Anorthositic,
    Basaltic,
    Felsic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MantleGeome {
    Rock,
    Ocean,
    Iron,
}

impl SurfaceGeome {
    /// Lists every surface geome
    pub const ALL: [SurfaceGeome; 3] = [
        SurfaceGeome::WaterIce,
        SurfaceGeome::Regolith,
        SurfaceGeome::ImpactEjecta,
    ];
}

impl CrustGeome {
    /// Lists every crust geome
    pub const ALL: [CrustGeome; 5] = [
        CrustGeome::Ice,
        CrustGeome::Mafic,
        CrustGeome::Anorthositic,
        CrustGeome::Basaltic,
        CrustGeome::Felsic,
    ];
}

impl MantleGeome {
    /// Lists every mantle geome
    pub const ALL: [MantleGeome; 3] = [MantleGeome::Rock, MantleGeome::Ocean, MantleGeome::Iron];
}

// TODO: More cool local features like:
// - Volcanoes, plumes, vents
/// Full slice down
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeomeStack {
    pub surface: Option<SurfaceGeome>,
    pub crust: CrustGeome,
    pub mantle: MantleGeome,
}

impl GeomeStack {
    pub const COUNT: usize =
        (SurfaceGeome::ALL.len() + 1) * CrustGeome::ALL.len() * MantleGeome::ALL.len();

    /// Where this stack sits in `GeomeStack::ALL`
    pub fn index(&self) -> usize {
        // "no surface" comes before all the real surfaces
        let surface = self.surface.map_or(0, |surface| surface as usize + 1);
        let crust = surface * CrustGeome::ALL.len() + self.crust as usize;
        crust * MantleGeome::ALL.len() + self.mantle as usize
    }

    /// Gives every geome stack that a tile can have
    pub fn all() -> Vec<GeomeStack> {
        let mut stacks = vec![];
        for surface in std::iter::once(None).chain(SurfaceGeome::ALL.map(Some)) {
            for crust in CrustGeome::ALL {
                for mantle in MantleGeome::ALL {
                    stacks.push(GeomeStack {
                        surface,
                        crust,
                        mantle,
                    });
                }
            }
        }
        stacks
    }

    pub fn layers(&self) -> Vec<GeomeRecipe> {
        let mut layers: Vec<GeomeRecipe> = self
            .surface
            .map(|surface| surface.recipe(self.crust))
            .into_iter()
            .collect();
        layers.push(self.crust.recipe());
        layers.push(self.mantle.recipe());
        layers
    }

    /// Get how much each layer contributes to a measurement made at a given depth sensitivity
    pub fn depth_weights(&self, depth_m: f64) -> Vec<(GeomeRecipe, f64)> {
        let mut top = 0.0;
        self.layers()
            .into_iter()
            .map(|layer| {
                let bottom = top + layer.thickness_m;
                // measurements get exponentially less sensitive as depth increases
                let weight = (-top / depth_m).exp() - (-bottom / depth_m).exp();
                top = bottom;
                (layer, weight)
            })
            .collect()
    }

    pub fn top(&self) -> GeomeRecipe {
        match self.surface {
            Some(surface) => surface.recipe(self.crust),
            None => self.crust.recipe(),
        }
    }

    pub fn spectrum(&self) -> Spectrum {
        SPECTRA[self.index()]
    }

    pub fn single_scattering_albedo(&self) -> f64 {
        self.spectrum().albedo[1]
    }
}

static SPECTRA: LazyLock<Vec<Spectrum>> = LazyLock::new(|| {
    GeomeStack::all()
        .iter()
        .map(|stack| stack.top().spectrum())
        .collect()
});

pub struct TrueGeomes(pub Vec<GeomeStack>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Surface,
    Crust,
    Mantle,
}

impl Layer {
    /// Lists every layer, from the top down
    pub const ALL: [Layer; 3] = [Layer::Surface, Layer::Crust, Layer::Mantle];

    /// Gives the geome of this layer in `stack`
    pub fn geome(self, stack: &GeomeStack) -> Geome {
        match self {
            Layer::Surface => Geome::Surface(stack.surface),
            Layer::Crust => Geome::Crust(stack.crust),
            Layer::Mantle => Geome::Mantle(stack.mantle),
        }
    }

    /// List every geome of this layer
    pub fn geomes(self) -> Vec<Geome> {
        match self {
            Layer::Surface => std::iter::once(None)
                .chain(SurfaceGeome::ALL.map(Some))
                .map(Geome::Surface)
                .collect(),
            Layer::Crust => CrustGeome::ALL.map(Geome::Crust).to_vec(),
            Layer::Mantle => MantleGeome::ALL.map(Geome::Mantle).to_vec(),
        }
    }
}

/// Names one geome in one layer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geome {
    Surface(Option<SurfaceGeome>),
    Crust(CrustGeome),
    Mantle(MantleGeome),
}

#[cfg(test)]
mod tests {
    use crate::sim::geomes::{CrustGeome, GeomeStack, MantleGeome, SurfaceGeome};

    fn over(surface: Option<SurfaceGeome>, crust: CrustGeome) -> GeomeStack {
        GeomeStack {
            surface,
            crust,
            mantle: MantleGeome::Rock,
        }
    }

    #[test]
    fn dust_darkens_the_crust_but_maria_stay_darker_than_highlands() {
        let dust = Some(SurfaceGeome::Regolith);
        assert!(
            over(dust, CrustGeome::Mafic).single_scattering_albedo()
                < over(None, CrustGeome::Mafic).single_scattering_albedo()
        );
        assert!(
            over(dust, CrustGeome::Mafic).single_scattering_albedo()
                < over(dust, CrustGeome::Anorthositic).single_scattering_albedo()
        );
    }

    #[test]
    fn frost_is_brighter_than_any_bare_crust() {
        for crust in CrustGeome::ALL {
            assert!(
                over(Some(SurfaceGeome::WaterIce), crust).single_scattering_albedo()
                    > over(None, crust).single_scattering_albedo()
            );
        }
    }

    #[test]
    fn each_stack_sits_at_its_own_index() {
        let stacks = GeomeStack::all();
        assert_eq!(stacks.len(), GeomeStack::COUNT);
        for (i, stack) in stacks.iter().enumerate() {
            assert_eq!(stack.index(), i, "{stack:?}");
        }
    }
}
