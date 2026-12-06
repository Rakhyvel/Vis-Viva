use apricot::{
    error::Error,
    opengl::{DrawOptions, Primitive, RawMesh},
    render::{assets::ProgramId, RenderContext},
};
use nalgebra_glm::Vec3;

pub struct Starbox {
    mesh: RawMesh,
    program: ProgramId,
}

impl Starbox {
    // TODO: Load it from the star csv that flight-sim has. Maybe choose a random star in there to be the game's sun, offset everything by it
    /// Create a starbox
    pub fn new(
        renderer: &RenderContext,
        num_stars: usize,
        ecliptic_normal: Vec3,
        galactic_concentration: f32,
    ) -> Result<Self, Error> {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let normal = ecliptic_normal.normalize();

        let mut data: Vec<f32> = Vec::with_capacity(num_stars * 4);
        for _ in 0..num_stars {
            // Uniform random point on unit sphere
            let x = rng.gen::<f32>() * 2.0 - 1.0;
            let y = rng.gen::<f32>() * 2.0 - 1.0;
            let z = rng.gen::<f32>() * 2.0 - 1.0;
            let mut dir = nalgebra_glm::vec3(x, y, z);

            // Bias toward the ecliptic
            let along_normal = dir.dot(&normal);
            dir -= normal * along_normal * galactic_concentration;
            let dir = dir.normalize();

            // Stars in plane are brighter on average
            let base_brightness = rng.gen::<f32>();
            let plane_factor = 1.0 - along_normal.abs(); // 1.0 in plane, 0.0 at poles
            let brightness = (base_brightness * (0.4 + 0.6 * plane_factor)).clamp(0.0, 1.0);

            data.extend_from_slice(&[dir.x, dir.y, dir.z, brightness]);
        }

        Ok(Self {
            mesh: RawMesh::new(&data, &[3, 1], Primitive::Points),
            program: renderer.add_program_from_source(
                include_str!("../shaders/starbox.vert"),
                include_str!("../shaders/starbox.frag"),
                None,
            )?,
        })
    }

    pub fn draw(&self, renderer: &RenderContext) {
        let view_proj = renderer.camera_view_proj();
        renderer
            .uniform(self.program, "u_view_matrix")
            .set_mat4(&view_proj.view);
        renderer
            .uniform(self.program, "u_proj_matrix")
            .set_mat4(&view_proj.proj);

        renderer.draw_raw(
            &self.mesh,
            self.program,
            &DrawOptions {
                depth_test: false,
                depth_write: false,
                culling: false,
                shader_point_size: true,
                ..Default::default()
            },
        );
    }
}
