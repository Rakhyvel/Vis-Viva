use nalgebra_glm::DVec3;

/// A component that stores a 64-bit floating point world position
#[derive(Clone, Copy, Debug)]
pub struct WorldPosition {
    pub pos: DVec3,
}
