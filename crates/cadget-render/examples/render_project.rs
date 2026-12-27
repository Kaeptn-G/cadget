//! cargo run -p cadget-render --example render_project -- IN.cadget OUT.png
use cadget_core::section::Section;
use cadget_render::{Camera, ViewOptions, render_png};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let scene = cadget_io::load_project(std::fs::File::open(&args[1]).unwrap()).unwrap();
    let mut cam = Camera::default();
    let (mut lo, mut hi) = (glam::DVec3::INFINITY, glam::DVec3::NEG_INFINITY);
    for v in scene.bodies.iter().flat_map(|b| b.mesh.vertices.iter()) {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    cam.frame(lo, hi);
    std::fs::write(
        &args[2],
        render_png(
            &scene,
            &cam,
            [800, 600],
            ViewOptions {
                grid: true,
                transparent: std::env::var_os("TRANSPARENT").is_some(),
                // The height above which to hide everything.
                section: std::env::var("SECTION")
                    .ok()
                    .and_then(|z| z.parse::<f64>().ok())
                    .and_then(|z| Section::new(glam::DVec3::Z * z, glam::DVec3::Z))
                    .map(Into::into),
            },
        )
        .unwrap(),
    )
    .unwrap();
}
