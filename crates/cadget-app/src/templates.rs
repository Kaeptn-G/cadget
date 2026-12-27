//! The templates the card shows: what the outlines that come with Cadget are
//! called, and the user's own, read from their folder on another thread with
//! a small picture of each.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use cadget_core::outline::{Outline, OutlineError};
use cadget_core::triangulate::triangulate_with_holes;
use cadget_core::{DVec3, Scene};
use cadget_io::{TemplateFile, TemplateFolder};
use cadget_render::{Camera, StandardView};
use eframe::egui::{ColorImage, TextureHandle};

use crate::lang::tr;

/// What can be put into the model with the Templates tool.
#[derive(Clone, Debug, PartialEq)]
pub enum Template {
    /// One that comes with Cadget: its shape, in common sizes.
    Outline(Outline),
    /// One of the user's own, in the size it was saved in.
    Saved { name: String, content: Arc<Scene> },
}

pub fn outline_name(outline: &Outline) -> &'static str {
    match outline {
        Outline::Hexagon { .. } => tr!("Hexagon"),
        Outline::Slot { .. } => tr!("Slot"),
        Outline::RoundedRectangle { .. } => tr!("Rounded rectangle"),
        Outline::Teardrop { .. } => tr!("Teardrop"),
        Outline::Keyhole { .. } => tr!("Keyhole"),
        Outline::DShape { .. } => tr!("D shape"),
    }
}

/// The sizes to type, in their order.
pub fn outline_sizes(outline: &Outline) -> &'static str {
    match outline {
        Outline::Hexagon { .. } => tr!("the width across flats"),
        Outline::Slot { .. } => tr!("width;length"),
        Outline::RoundedRectangle { .. } => tr!("width;length;radius"),
        Outline::Teardrop { .. } => tr!("the diameter"),
        Outline::Keyhole { .. } => tr!("head;slot;length"),
        Outline::DShape { .. } => tr!("diameter;flat"),
    }
}

/// What it is good for, and common sizes.
pub fn outline_help(outline: &Outline) -> &'static str {
    match outline {
        Outline::Hexagon { .. } => tr!(
            "Nuts and screw heads. Width across flats: M3: 5.5mm · M4: 7mm · M5: 8mm · M6: 10mm · M8: 13mm. For a pocket add about 0.3mm."
        ),
        Outline::Slot { .. } => tr!(
            "For screws you can shift. The length is from end to end. Width: M3: 3.4mm · M4: 4.5mm · M5: 5.5mm · M6: 6.6mm."
        ),
        Outline::RoundedRectangle { .. } => {
            tr!("Cases and lids. The radius is that of the corners, for example 40;30;3.")
        }
        Outline::Teardrop { .. } => tr!(
            "Holes through walls that print without supports: the tip has to point up. Diameter for screws: M3: 3.4mm · M4: 4.5mm · M5: 5.5mm."
        ),
        Outline::Keyhole { .. } => tr!(
            "Hangs a part on a screw. The length is how far the screw slides. For a 4 mm screw with an 8 mm head: 9;4.5;10."
        ),
        Outline::DShape { .. } => tr!(
            "Motor shafts and knobs. The second size is from the flat side to the round one: many small motors have 5;4.5. For a hole add about 0.2 to both."
        ),
    }
}

/// Why the typed sizes give no outline.
pub fn outline_error(e: OutlineError) -> String {
    let mm = |v: f64| format!("{v:.2}");
    match e {
        OutlineError::TooSmall(_) => tr!("every size must be at least 0.01 mm").into(),
        OutlineError::TooLarge(_) => tr!("that is too large").into(),
        OutlineError::ShorterThanWide { width } => {
            tr!(
                "the length must be at least the width, {width} mm",
                width = mm(width)
            )
        }
        OutlineError::Radius { most } => tr!(
            "the radius must be between 0 and half of the shorter side, {most} mm",
            most = mm(most)
        ),
        OutlineError::SlotTooWide { head } => tr!(
            "the slot must be narrower than the head, {head} mm",
            head = mm(head)
        ),
        OutlineError::SlotTooShort { least } => tr!(
            "the length must be at least {least} mm, so that the slot leaves the circle",
            // Rounded up, so that it can be typed.
            least = mm((least * 100.0).ceil() / 100.0)
        ),
        OutlineError::FlatTooLarge { diameter } => tr!(
            "the second size, to the flat side, must be less than the diameter, {diameter} mm",
            diameter = mm(diameter)
        ),
    }
}

/// One of the user's templates.
#[derive(Clone)]
pub struct Item {
    pub file: TemplateFile,
    /// Tells whether the file has changed since.
    stamp: Option<(SystemTime, u64)>,
    /// `Err` says why it cannot be used.
    pub content: Result<Arc<Scene>, String>,
    pub picture: Option<ColorImage>,
    /// The picture on the graphics card, once shown.
    pub texture: Option<TextureHandle>,
}

/// The user's own templates, as last read from their folder.
#[derive(Default)]
pub struct Shelf {
    pub folder: Option<TemplateFolder>,
    pub items: Vec<Item>,
    /// Why the folder could not be read.
    pub problem: Option<String>,
    reading: Option<Receiver<Result<Vec<Item>, String>>>,
    /// Something changed while it was read.
    again: bool,
}

impl Shelf {
    pub fn new(folder: Option<TemplateFolder>) -> Self {
        Shelf {
            folder,
            ..Default::default()
        }
    }

    /// Reads the folder again on another thread; files that did not change are
    /// not read twice.
    pub fn refresh(&mut self) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if self.reading.is_some() {
            self.again = true;
            return;
        }
        let known = self.items.clone();
        let (tx, rx) = channel();
        let read = move || {
            let _ = tx.send(read(&folder, &known));
        };
        let thread = std::thread::Builder::new().name("cadget templates".into());
        match thread.spawn(read) {
            Ok(_) => self.reading = Some(rx),
            Err(e) => self.problem = Some(e.to_string()),
        }
    }

    /// Takes over what [`Self::refresh`] has read. Returns whether it is at rest.
    pub fn poll(&mut self) -> bool {
        let Some(reading) = &self.reading else {
            return true;
        };
        match reading.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(items)) => (self.items, self.problem) = (items, None),
            Ok(Err(e)) => self.problem = Some(e),
            Err(TryRecvError::Disconnected) => self.problem = Some("reading failed".into()),
        }
        self.reading = None;
        if std::mem::take(&mut self.again) {
            self.refresh();
        }
        self.reading.is_none()
    }
}

fn read(folder: &TemplateFolder, known: &[Item]) -> Result<Vec<Item>, String> {
    let files = folder.files().map_err(|e| e.to_string())?;
    let read = |file: TemplateFile| {
        let stamp = std::fs::metadata(&file.path)
            .and_then(|m| Ok((m.modified()?, m.len())))
            .ok();
        let same = |i: &&Item| i.file == file && i.stamp == stamp && stamp.is_some();
        if let Some(item) = known.iter().find(same) {
            return item.clone();
        }
        let load = || {
            let scene = file.load().map_err(|e| e.to_string())?;
            let picture = picture(&scene);
            Ok((Arc::new(scene), picture))
        };
        // One odd file must not take the others with it.
        let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load))
            .unwrap_or_else(|_| Err("reading failed".into()));
        let (content, picture) = match loaded {
            Ok((content, picture)) => (Ok(content), Some(picture)),
            Err(e) => (Err(e), None),
        };
        Item {
            file,
            stamp,
            content,
            picture,
            texture: None,
        }
    };
    Ok(files.into_iter().map(read).collect())
}

/// Size of a [`picture`] in pixels, and how many samples each has per axis.
pub const PICTURE: [usize; 2] = [128, 96];
const SAMPLES: usize = 2;

/// A small picture of `scene`: flat drawings from above, Bodies from the
/// corner. It is grey, to be tinted, and transparent around the shape.
fn picture(scene: &Scene) -> ColorImage {
    let view = match scene.bodies.is_empty() {
        true => DVec3::Z,
        false => {
            let mut camera = Camera::default();
            camera.set_view(StandardView::Iso);
            (camera.eye() - camera.target).normalize()
        }
    };
    let right = match view.z > 0.999 {
        true => DVec3::X,
        false => DVec3::Z.cross(view).normalize(),
    };
    let up = view.cross(right);
    // Towards the right, down and towards the viewer.
    let flat = |p: DVec3| DVec3::new(p.dot(right), -p.dot(up), p.dot(view));

    let mut triangles: Vec<([DVec3; 3], f64)> = Vec::new();
    let mut lines: Vec<[DVec3; 2]> = Vec::new();
    let light = (view + up * 0.6 - right * 0.4).normalize();
    for b in scene.visible_bodies() {
        let cached = b.cached();
        // Also for the preview, once it hangs on the cursor.
        cached.warm();
        let at = |i: u32| flat(b.mesh.vertices[i as usize]);
        for t in cached.triangles() {
            let [p, q, r] = t.v.map(|i| b.mesh.vertices[i as usize]);
            let n = (q - p).cross(r - p).normalize_or_zero();
            triangles.push((t.v.map(at), 0.5 + 0.45 * n.dot(light).max(0.0)));
        }
        lines.extend(cached.feature_edges().0.iter().map(|e| e.map(at)));
    }
    for s in &scene.sketch {
        let points: Vec<DVec3> = s.loops().flatten().map(|p| flat(*p)).collect();
        for t in triangulate_with_holes(&s.outline, &s.holes, s.normal) {
            triangles.push((t.map(|i| points[i]), 0.85));
        }
        for ring in s.loops() {
            let ends = (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]);
            lines.extend(ends.map(|e| e.map(flat)));
        }
    }
    lines.extend(scene.edges.iter().map(|e| [flat(e.a), flat(e.b)]));

    let points = || {
        let corners = triangles.iter().flat_map(|(t, _)| t);
        corners.chain(lines.iter().flatten()).copied()
    };
    let lo = points().fold(DVec3::INFINITY, DVec3::min);
    let hi = points().fold(DVec3::NEG_INFINITY, DVec3::max);
    let [w, h] = PICTURE.map(|n| n * SAMPLES);
    let margin = 4.0 * SAMPLES as f64;
    let size = (hi - lo).max(DVec3::splat(1e-9));
    let scale = ((w as f64 - 2.0 * margin) / size.x).min((h as f64 - 2.0 * margin) / size.y);
    let middle = (lo + hi) / 2.0;
    let place = |p: DVec3| {
        let q = (p - middle) * scale;
        DVec3::new(q.x + w as f64 / 2.0, q.y + h as f64 / 2.0, q.z)
    };

    // The nearest thing at each sample, and how bright it is.
    let mut depth = vec![f64::NEG_INFINITY; w * h];
    let mut shade: Vec<Option<f64>> = vec![None; w * h];
    let mut dot = |x: i64, y: i64, z: f64, s: f64| {
        if (0..w as i64).contains(&x) && (0..h as i64).contains(&y) {
            let i = y as usize * w + x as usize;
            if z > depth[i] {
                (depth[i], shade[i]) = (z, Some(s));
            }
        }
    };
    for (t, s) in &triangles {
        let [a, b, c] = t.map(place);
        let area = (b - a).truncate().perp_dot((c - a).truncate());
        if area.abs() < 1e-9 {
            continue;
        }
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        for y in (lo.y - 0.5).ceil() as i64..=(hi.y - 0.5).floor() as i64 {
            for x in (lo.x - 0.5).ceil() as i64..=(hi.x - 0.5).floor() as i64 {
                let p = DVec3::new(x as f64 + 0.5, y as f64 + 0.5, 0.0);
                let part =
                    |q: DVec3, r: DVec3| (q - p).truncate().perp_dot((r - p).truncate()) / area;
                let (u, v, w) = (part(b, c), part(c, a), part(a, b));
                if u >= -1e-9 && v >= -1e-9 && w >= -1e-9 {
                    dot(x, y, a.z * u + b.z * v + c.z * w, *s);
                }
            }
        }
    }
    for e in &lines {
        let [a, b] = e.map(place);
        let steps = (b - a).truncate().length().ceil().max(1.0) as usize;
        for i in 0..=steps {
            let p = a.lerp(b, i as f64 / steps as f64);
            // In front of the Faces beside it, and two samples wide.
            for (dx, dy) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
                let (x, y) = (p.x.round() as i64 + dx, p.y.round() as i64 + dy);
                dot(x, y, p.z + 2.0, 0.2);
            }
        }
    }

    let mut rgba = Vec::with_capacity(PICTURE[0] * PICTURE[1] * 4);
    for y in 0..PICTURE[1] {
        for x in 0..PICTURE[0] {
            let samples = (0..SAMPLES * SAMPLES).filter_map(|i| {
                let (dx, dy) = (i % SAMPLES, i / SAMPLES);
                shade[(y * SAMPLES + dy) * w + x * SAMPLES + dx]
            });
            let (sum, count) = samples.fold((0.0, 0), |(sum, n), s| (sum + s, n + 1));
            let grey = (sum / f64::from(count.max(1)) * 255.0).round() as u8;
            let covered = f64::from(count) / (SAMPLES * SAMPLES) as f64;
            rgba.extend([grey, grey, grey, (covered * 255.0).round() as u8]);
        }
    }
    ColorImage::from_rgba_unmultiplied(PICTURE, &rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{DrawOutline, PushPull};
    use cadget_core::{Command, Document, template_of};

    fn covered(image: &ColorImage) -> usize {
        image.pixels().iter().filter(|p| p.a() > 0).count()
    }

    #[test]
    fn pictures_show_drawings_and_bodies_and_leave_a_margin() {
        for outline in Outline::ALL {
            let mut doc = Document::new();
            let draw = Command::DrawOutline(DrawOutline {
                outline,
                center: [30.0, 0.0, 0.0],
                normal: None,
                x_axis: None,
            });
            let face = doc.execute(&draw).unwrap().created[0];
            let flat = picture(&template_of(doc.scene(), &[face]).unwrap());
            let pull = PushPull {
                face,
                distance: 4.0,
            };
            let body = doc.execute(&Command::PushPull(pull)).unwrap().created[0];
            let solid = picture(&template_of(doc.scene(), &[body]).unwrap());
            for image in [flat, solid] {
                let [w, h] = PICTURE;
                assert_eq!(image.resolution(), [w, h]);
                assert!(covered(&image) > w * h / 10, "{outline:?}");
                let mut edge = (0..w).chain((0..w).map(|x| (h - 1) * w + x));
                assert!(edge.all(|i| image.pixels()[i].a() == 0));
            }
        }
    }

    #[test]
    fn a_picture_of_a_single_line_or_nothing_does_not_fail() {
        let line: Scene = serde_json::from_value(serde_json::json!({
            "next_id": 1, "sketch": [], "bodies": [],
            "edges": [{ "id": 1, "a": [0.0, 0.0, 0.0], "b": [0.0, 0.0, 5.0] }],
        }))
        .unwrap();
        assert!(covered(&picture(&line)) > 0);
        assert_eq!(covered(&picture(&Scene::default())), 0);
    }

    #[test]
    fn typed_sizes_at_the_named_limit_are_taken() {
        let [.., keyhole, _] = Outline::ALL;
        let e = keyhole.with_sizes(&[9.0, 4.5, 3.0]).unwrap().points();
        let said = outline_error(e.unwrap_err());
        assert!(said.contains("at least 3.90 mm"), "{said}");
        let outline = keyhole.with_sizes(&[9.0, 4.5, 3.9]).unwrap();
        assert!(outline.points().is_ok());
    }
}
