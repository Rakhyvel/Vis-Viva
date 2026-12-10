#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceGeome {
    WaterIce,
    Regolith,
    ImpactEjecta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrustGeome {
    Ice,
    Mafic,
    Anorthositic,
    Basaltic,
    Silicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MantleGeome {
    Rock,
    Ocean,
    Iron,
}
