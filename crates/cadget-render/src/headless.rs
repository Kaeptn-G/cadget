//! Headless rendering to PNG, without a window (used by the `render_view` agent tool).

use cadget_core::Scene;
use cadget_core::section::SectionView;
use egui_wgpu::wgpu;

use crate::{BodyDraw, Camera, Highlight, Palette, Renderer, SceneGeometry, body_draws};

/// How [`render_png`] shows a scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewOptions {
    /// Draw the ground grid and axes.
    pub grid: bool,
    /// See through Bodies ([`Renderer::set_transparent`]).
    pub transparent: bool,
    /// Show only one side of a plane ([`Renderer::set_section`]).
    pub section: Option<SectionView>,
}

/// Renders `scene` from `camera` and returns a PNG image.
pub fn render_png(
    scene: &Scene,
    camera: &Camera,
    size: [u32; 2],
    options: ViewOptions,
) -> Result<Vec<u8>, String> {
    let draws = body_draws(scene, &Highlight::default(), &Palette::light());
    render_draws(scene, &draws, camera, size, options)
}

fn render_draws(
    scene: &Scene,
    draws: &[BodyDraw],
    camera: &Camera,
    size: [u32; 2],
    options: ViewOptions,
) -> Result<Vec<u8>, String> {
    // One at a time: graphics drivers have crashed when several devices were
    // created and dropped at once on different threads.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let instance = wgpu::Instance::default();
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|e| format!("no GPU adapter: {e}"))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| e.to_string())?;

    let mut renderer = Renderer::new(&device, &queue);
    renderer.set_transparent(options.transparent);
    renderer.set_section(options.section);
    let palette = Palette::light();
    let mut geometry = SceneGeometry::from_scene(scene, Highlight::default(), &palette);
    let d = camera.distance;
    geometry.add_guides(
        scene,
        &Highlight::default(),
        camera.target,
        d * 20.0,
        d / 80.0,
        &palette,
    );
    if options.grid {
        let extent = (camera.distance * 2.0).clamp(10.0, 5000.0);
        geometry.add_grid(
            extent,
            10f64.powf((extent / 20.0).log10().floor()).max(0.01),
            &palette,
        );
    }
    renderer.set_scene(scene, draws, &geometry);
    renderer.render(camera, size);
    let texture = renderer.output_texture().expect("rendered");

    let [w, h] = size;
    let unpadded = w * 4;
    let padded =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cadget readback"),
        size: (padded * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    let data = slice.get_mapped_range().map_err(|e| format!("{e:?}"))?;
    let mut rgba = Vec::with_capacity((unpadded * h) as usize);
    for row in data.chunks(padded as usize) {
        rgba.extend_from_slice(&row[..unpadded as usize]);
    }
    drop(data);
    // The texture encodes what is written to it as sRGB, but the palette's
    // colours are meant to be shown as they are, like in the window.
    let plain: Vec<u8> = (0..=255u8)
        .map(|v| {
            let v = f32::from(v) / 255.0;
            let linear = if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            (linear * 255.0).round() as u8
        })
        .collect();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        for v in &mut pixel[..3] {
            *v = plain[usize::from(*v)];
        }
    }

    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    }
    Ok(png_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::EntityId;
    use cadget_core::command::{DrawRectangle, PushPull, SetColor};
    use cadget_core::section::Section;
    use cadget_core::{Color, Command, Document};

    fn add_box(doc: &mut Document, lo: [f64; 3], size: f64) {
        let face = doc
            .execute(&Command::DrawRectangle(DrawRectangle {
                corner: lo,
                width: size,
                depth: size,
                ..Default::default()
            }))
            .unwrap()
            .created[0];
        doc.execute(&Command::PushPull(PushPull {
            face,
            distance: size,
        }))
        .unwrap();
    }

    /// The picture's RGBA bytes, or `None` on a machine without a GPU.
    fn pixels(scene: &Scene, transparent: bool) -> Option<Vec<u8>> {
        view(
            scene,
            ViewOptions {
                transparent,
                ..Default::default()
            },
        )
    }

    fn view(scene: &Scene, options: ViewOptions) -> Option<Vec<u8>> {
        let mut camera = Camera::default();
        camera.frame(glam::DVec3::ZERO, glam::DVec3::splat(20.0));
        let png = match render_png(scene, &camera, [200, 150], options) {
            Ok(png) => png,
            Err(e) if e.contains("adapter") => return None,
            Err(e) => panic!("{e}"),
        };
        Some(decode(png))
    }

    fn decode(png: Vec<u8>) -> Vec<u8> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut out).unwrap();
        out
    }

    /// Shows what lies below z = `z`.
    fn below(z: f64) -> ViewOptions {
        ViewOptions {
            section: Section::new(glam::DVec3::Z * z, glam::DVec3::Z).map(SectionView::from),
            ..Default::default()
        }
    }

    /// Pixels in the colour of cut material, seen from above.
    fn cut_pixels(rgba: &[u8]) -> usize {
        // The light's strength varies, the ratio of the channels does not.
        let [r, _, b, _] = Palette::light().section;
        rgba.chunks(4)
            .filter(|p| p[2] > 40 && (f32::from(p[0]) / f32::from(p[2]) - r / b).abs() < 0.1)
            .count()
    }

    #[test]
    fn the_background_has_the_colour_of_the_palette() {
        let mut doc = Document::new();
        add_box(&mut doc, [0.0; 3], 20.0);
        let Some(rgba) = pixels(doc.scene(), false) else {
            return;
        };
        for (shown, wanted) in rgba.iter().zip(Palette::light().background) {
            assert!((f32::from(*shown) - wanted * 255.0).abs() <= 1.5);
        }
    }

    #[test]
    fn a_body_shows_its_own_color() {
        let mut doc = Document::new();
        add_box(&mut doc, [0.0; 3], 20.0);
        let Some(plain) = pixels(doc.scene(), false) else {
            return;
        };
        let red = |rgba: &[u8]| {
            let is_red = |p: &&[u8]| p[0] > 60 && u32::from(p[0]) > 3 * u32::from(p[1]);
            rgba.chunks(4).filter(is_red).count()
        };
        assert_eq!(red(&plain), 0);
        let ids = vec![doc.scene().bodies[0].id];
        let color = Some(Color([255, 0, 0]));
        doc.execute(&Command::SetColor(SetColor { ids, color }))
            .unwrap();
        let colored = pixels(doc.scene(), false).unwrap();
        assert!(red(&colored) > 1000, "{} pixels", red(&colored));
    }

    #[test]
    fn a_section_hides_one_side_and_fills_the_cut() {
        let mut doc = Document::new();
        add_box(&mut doc, [0.0; 3], 20.0);
        let Some(whole) = view(doc.scene(), ViewOptions::default()) else {
            return;
        };
        assert_eq!(cut_pixels(&whole), 0);
        let half = view(doc.scene(), below(10.0)).unwrap();
        assert!(cut_pixels(&half) > 1000, "{} pixels", cut_pixels(&half));
        // Above everything it hides nothing.
        assert_eq!(view(doc.scene(), below(30.0)).unwrap(), whole);
        // Along the top Face the material ends there: nothing is cut, and
        // the Face is shown.
        assert_eq!(view(doc.scene(), below(20.0)).unwrap(), whole);
    }

    #[test]
    fn a_section_can_leave_other_bodies_whole() {
        let mut doc = Document::new();
        add_box(&mut doc, [0.0; 3], 8.0);
        add_box(&mut doc, [12.0, 0.0, 0.0], 8.0);
        let opening = |bodies: Option<Vec<EntityId>>| ViewOptions {
            section: below(4.0).section.map(|s| SectionView { bodies, ..s }),
            ..Default::default()
        };
        let first = doc.scene().bodies[0].id;
        let Some(both) = view(doc.scene(), opening(None)) else {
            return;
        };
        let one = cut_pixels(&view(doc.scene(), opening(Some(vec![first]))).unwrap());
        let both = cut_pixels(&both);
        assert!(one > 100 && one < both * 3 / 4, "{one} of {both} pixels");
        let whole = view(doc.scene(), ViewOptions::default()).unwrap();
        assert_eq!(view(doc.scene(), opening(Some(Vec::new()))).unwrap(), whole);
    }

    #[test]
    fn the_cut_of_an_inner_body_covers_the_one_around_it() {
        let mut doc = Document::new();
        add_box(&mut doc, [7.0; 3], 6.0);
        add_box(&mut doc, [0.0; 3], 20.0);
        let section = below(10.0).section;
        let inner = doc.scene().bodies[0].id;
        let palette = Palette::light();
        let highlight = Highlight {
            selected_entities: vec![inner],
            ..Default::default()
        };
        // Tinted, the inner one's pixels are no longer in the plain colour.
        let Some(plain) = view(doc.scene(), below(10.0)) else {
            return;
        };
        let mut only_inner = doc.scene().clone();
        only_inner.bodies.truncate(1);
        let expected = cut_pixels(&view(&only_inner, below(10.0)).unwrap());
        let draws = body_draws(doc.scene(), &highlight, &palette);
        let mut camera = Camera::default();
        camera.frame(glam::DVec3::ZERO, glam::DVec3::splat(20.0));
        let options = ViewOptions {
            section,
            ..Default::default()
        };
        let png = render_draws(doc.scene(), &draws, &camera, [200, 150], options).unwrap();
        let tinted = cut_pixels(&plain) - cut_pixels(&decode(png));
        assert!(
            tinted.abs_diff(expected) < expected / 5,
            "{tinted} of {expected} pixels"
        );
    }

    #[test]
    fn a_face_on_the_plane_with_its_material_hidden_is_not_shown() {
        let mut doc = Document::new();
        add_box(&mut doc, [0.0; 3], 20.0);
        let Some(shown) = view(doc.scene(), below(-1.0)) else {
            return;
        };
        let fill = |rgba: &[u8]| rgba.chunks(4).filter(|p| **p != rgba[..4]).count();
        assert_eq!(fill(&shown), 0);
        // Only the outline of the bottom Face remains at most.
        let at_bottom = view(doc.scene(), below(0.0)).unwrap();
        assert!(fill(&at_bottom) < 1000, "{} pixels", fill(&at_bottom));
    }

    #[test]
    fn a_box_inside_another_shows_only_when_transparent() {
        let mut outer = Document::new();
        add_box(&mut outer, [0.0; 3], 20.0);
        let mut both = Document::from_scene(outer.scene().clone());
        add_box(&mut both, [7.0; 3], 6.0);
        let Some(plain) = pixels(outer.scene(), false) else {
            return;
        };
        assert_eq!(Some(plain.clone()), pixels(both.scene(), false));
        let seen_through = pixels(outer.scene(), true).unwrap();
        assert_ne!(plain, seen_through);
        let with_inner = pixels(both.scene(), true).unwrap();
        let changed = seen_through
            .chunks(4)
            .zip(with_inner.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 200, "only {changed} pixels show the inner box");
        assert!(with_inner.chunks(4).all(|p| p[3] == 255), "picture opaque");
    }
}
