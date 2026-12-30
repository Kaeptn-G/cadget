//! Drawing the viewport: the scene with previews and highlights, and what the
//! tools show on top of it.

use super::*;

impl CadgetApp {
    pub(super) fn paint(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let (shown_scene, placed) = match &self.tools.preview {
            Some(cmd) => {
                let session = lock_session(&self.session);
                let before = self.preview_cache.take();
                let refused = before.as_ref().and_then(|c| c.refusal.clone());
                let cached =
                    before.filter(|c| c.command == *cmd && c.revision == session.doc.revision());
                let c = cached.unwrap_or_else(|| preview_of(cmd, &session.doc));
                drop(session);
                self.tell_refusal(refused.as_ref(), c.refusal.as_ref());
                let c = self.preview_cache.insert(c);
                (c.scene.clone(), c.placed.clone())
            }
            None => (self.session().doc.scene().clone(), None),
        };
        let mut highlight = Highlight {
            hovered: match self.tools.tool {
                ToolKind::PushPull => self.hover.map(|h| h.face),
                ToolKind::Scale if self.tools.scale_faces => self.hover.map(|h| h.face),
                ToolKind::Rotate if self.tools.rotate_faces => {
                    self.hover.filter(|h| h.body.is_some()).map(|h| h.face)
                }
                ToolKind::Edges if self.hover_sharp.is_none() && !self.takes_whole_body() => {
                    self.hover.filter(|h| h.body.is_some()).map(|h| h.face)
                }
                ToolKind::Color if self.body_to_color().is_none() => {
                    self.hover.filter(|h| h.body.is_some()).map(|h| h.face)
                }
                ToolKind::LayFlat => self.hover.filter(|h| h.body.is_some()).map(|h| h.face),
                ToolKind::Drop if self.tools.pending.is_some() => {
                    self.hover.filter(|h| h.body.is_some()).map(|h| h.face)
                }
                _ => None,
            },
            selected: match self.tools.pending {
                Some(Pending::PushPull { face, .. } | Pending::ScaleFace { face, .. }) => {
                    Some(face)
                }
                Some(Pending::Placed { face, .. } | Pending::Rotate { face, .. }) => face,
                _ => None,
            },
            hovered_entities: match (self.tools.tool, &self.tools.preview, self.tools.pending) {
                (ToolKind::Scale, ..) if self.tools.scale_faces => Vec::new(),
                (ToolKind::Rotate, ..) if self.tools.rotate_faces => Vec::new(),
                (ToolKind::Edges, ..) => self.whole_body_to_pick().into_iter().collect(),
                (ToolKind::Section, ..) if self.chooses_cut_body() => {
                    self.cut_body_at_cursor().into_iter().collect()
                }
                (ToolKind::Color, ..) => self.body_to_color().into_iter().collect(),
                (ToolKind::Boolean, None, _) => self.hovered_body().into_iter().collect(),
                (
                    ToolKind::Select
                    | ToolKind::Move
                    | ToolKind::Rotate
                    | ToolKind::Scale
                    | ToolKind::Drop,
                    _,
                    None,
                ) if self.selection.is_empty() || self.tools.tool == ToolKind::Select => {
                    self.hovered_entity().into_iter().collect()
                }
                _ => Vec::new(),
            },
            selected_entities: match self.tools.pending {
                // With one under the cursor the preview shows it as the base.
                Some(Pending::BooleanBase) => match &self.tools.preview {
                    Some(Command::Boolean(b)) => vec![b.target],
                    _ => self.tools.targets.clone(),
                },
                Some(Pending::Boolean { target }) if self.tools.preview.is_none() => vec![target],
                Some(
                    Pending::Move { .. }
                    | Pending::Rotate { face: None, .. }
                    | Pending::Scale { .. }
                    | Pending::ScaleBy { .. }
                    | Pending::Placed { .. },
                ) => self.tools.targets.clone(),
                _ => self.selection.clone(),
            },
        };
        // A Group lights up through the Bodies inside it.
        highlight.hovered_entities = self.with_members(highlight.hovered_entities);
        highlight.selected_entities = self.with_members(highlight.selected_entities);
        let palette = theme::palette(ui.ctx().theme());
        let mut geometry = SceneGeometry::from_scene(&shown_scene, highlight.clone(), &palette);
        let mut draws = body_draws(&shown_scene, &highlight, &palette);
        if let Some(p) = &placed {
            let mut copies = Vec::new();
            for d in draws.iter_mut().filter(|d| p.bodies.contains(&d.body)) {
                if p.copy {
                    if d.face.is_none() {
                        copies.push(BodyDraw {
                            model: Some(p.matrix),
                            tint: None,
                            ..d.clone()
                        });
                    }
                } else {
                    d.model = Some(p.matrix);
                }
            }
            draws.extend(copies);
        }
        if let Some((lo, hi)) = self
            .open_group
            .and_then(|g| cadget_core::measure::bounds(&shown_scene, &[g]))
        {
            add_box(
                &mut geometry,
                lo,
                hi,
                self.mm_per_px(rect, (lo + hi) / 2.0) * 6.0,
            );
        }
        let d = self.camera.distance;
        geometry.add_guides(
            &shown_scene,
            &highlight,
            self.camera.target,
            d * 20.0,
            d / 80.0,
            &palette,
        );
        // The Section tool shows its plane as a frame around what it would cut.
        if let (ToolKind::Section, Some(s), Some((lo, hi))) = (
            self.tools.tool,
            self.tools.section,
            cadget_core::measure::bounds(&shown_scene, &self.tools.section_bodies),
        ) {
            let [r, g, b, _] = palette.select;
            geometry.add_loop(&section_frame(&s, lo, hi), [r, g, b, 1.0]);
        }
        let grid_extent = (self.camera.distance * 2.0).clamp(10.0, 5000.0);
        let grid_step = 10f64.powf((grid_extent / 20.0).log10().floor()).max(0.01);
        geometry.add_grid(grid_extent, grid_step, &palette);

        let Some(vp) = &mut self.viewport else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr!("wgpu unavailable"),
                egui::FontId::default(),
                egui::Color32::RED,
            );
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let size = [
            (rect.width() * ppp).round() as u32,
            (rect.height() * ppp).round() as u32,
        ];
        vp.renderer.set_palette(palette);
        vp.renderer.set_transparent(self.transparent);
        vp.renderer
            .set_section(self.tools.section_view(&shown_scene));
        vp.renderer.set_scene(&shown_scene, &draws, &geometry);
        let recreated = vp.renderer.render(&self.camera, size);
        if recreated || vp.texture.is_none() {
            let view = vp.renderer.output_view().expect("rendered");
            let mut r = vp.render_state.renderer.write();
            match vp.texture {
                Some(id) => r.update_egui_texture_from_wgpu_texture(
                    &vp.render_state.device,
                    view,
                    wgpu::FilterMode::Linear,
                    id,
                ),
                None => {
                    vp.texture = Some(r.register_native_texture(
                        &vp.render_state.device,
                        view,
                        wgpu::FilterMode::Linear,
                    ))
                }
            }
        }
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(
            vp.texture.expect("registered"),
            rect,
            uv,
            egui::Color32::WHITE,
        );

        self.paint_unrepaired(ui, rect);
        self.paint_protractor(ui, rect);
        if let (Some(a), Some(b)) = (self.drag_start, self.mouse(ui)) {
            let r = Rect::from_two_pos(a, b);
            let color = theme::Colors::of(ui.ctx().theme()).accent;
            let painter = ui.painter_at(rect);
            painter.rect_filled(r, 0.0, color.gamma_multiply(0.08));
            let stroke = egui::Stroke::new(1.0, color);
            if b.x >= a.x {
                painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
            } else {
                let c = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ];
                painter.extend(egui::Shape::dashed_line(&c, stroke, 5.0, 3.0));
            }
        }
        self.paint_scale_handles(ui, rect);
        self.paint_pins(ui, rect);
        self.paint_edges(ui, rect);
        self.paint_tape(ui, rect);
        self.paint_inference(ui, rect);

        // Live dimension next to the cursor
        let colors = theme::Colors::of(ui.ctx().theme());
        let cursor = self.mouse(ui);
        if let (Some(label), Some(p)) = (self.tools.label(), cursor) {
            value_chip(ui, &colors, p + Vec2::new(14.0, 14.0), label);
        }
        // Input repaints at once; this only picks up changes from elsewhere
        // (agents over MCP, the chat) without drawing every frame.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// Rotate's protractor: a ring with 15° ticks in the rotation plane, the
    /// 0° direction once set, and a line to the cursor.
    fn paint_protractor(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Shape, Stroke};
        let (center, axis, reference) = match (self.tools.pending, self.inference) {
            (
                Some(Pending::Rotate {
                    center,
                    axis,
                    reference,
                    ..
                }),
                _,
            ) => (center, axis, reference),
            (None, _) if self.tools.tool == ToolKind::Rotate && self.tools.rotate_faces => {
                let Some((_, center, normal)) = self.cursor(rect, None).turning_face() else {
                    return;
                };
                (center, self.tools.tilt_axis(normal), None)
            }
            (None, Some(i)) if self.tools.tool == ToolKind::Rotate => {
                let (center, plane) = self.cursor(rect, None).drawing_start(&i);
                (center, self.tools.rotate_axis(plane.normal), None)
            }
            _ => return,
        };
        let Some((u, v)) = drawing_axes(axis, None) else {
            return;
        };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let color = Axis::of(axis).map_or(theme::Colors::of(ui.ctx().theme()).muted, axis_color);
        let stroke = Stroke::new(1.5, color);
        let radius = 45.0 * self.mm_per_px(rect, center);
        let at = |deg: f64, r: f64| {
            let a = deg.to_radians();
            center + (u * a.cos() + v * a.sin()) * r
        };
        let ring: Option<Vec<Pos2>> = (0..=72).map(|k| pos(at(k as f64 * 5.0, radius))).collect();
        if let Some(ring) = ring {
            painter.add(Shape::line(ring, stroke));
        }
        for k in 0..24 {
            let deg = k as f64 * 15.0;
            let inner = if k % 6 == 0 { 0.75 } else { 0.88 };
            if let (Some(a), Some(b)) = (pos(at(deg, radius * inner)), pos(at(deg, radius))) {
                painter.line_segment([a, b], stroke);
            }
        }
        if let Some(c) = pos(center) {
            painter.circle_filled(c, 3.0, color);
            if let Some(r) = reference.and_then(|r| pos(center + r * radius * 1.3)) {
                painter.line_segment([c, r], Stroke::new(2.0, color));
            }
            if let Some(p) = reference.and(self.inference).and_then(|i| pos(i.point)) {
                painter.extend(Shape::dashed_line(
                    &[c, p],
                    Stroke::new(1.5, color),
                    6.0,
                    4.0,
                ));
            }
        }
    }

    /// The pins set for the next cut as discs on the section plane, red where
    /// one does not fit, and what a click would do.
    fn paint_pins(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Shape, Stroke};
        let Some(s) = self
            .tools
            .section
            .filter(|_| self.tools.tool == ToolKind::Section)
        else {
            return;
        };
        let colors = theme::Colors::of(ui.ctx().theme());
        let bad = egui::Color32::from_rgb(217, 45, 45);
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let (u, v) = drawing_axes(s.normal, None).expect("the normal has unit length");
        let r = self.settings.pins.hole_radius();
        let disc = |center: DVec3, color: egui::Color32, fill: f32| {
            let ring: Option<Vec<Pos2>> = (0..48)
                .map(|k| {
                    let a = (k as f64 * 7.5).to_radians();
                    let p = to_screen(center + (u * a.cos() + v * a.sin()) * r)?;
                    Some(Pos2::new(p.x as f32, p.y as f32))
                })
                .collect();
            if let Some(ring) = ring {
                let stroke = Stroke::new(2.0, color);
                painter.add(Shape::convex_polygon(
                    ring,
                    color.gamma_multiply(fill),
                    stroke,
                ));
            }
        };
        let pins = self.tools.pins();
        for (i, p) in pins.iter().enumerate() {
            let mut others = pins.clone();
            others.remove(i);
            let fits = self.check_pin(*p, &others).is_ok();
            let removing = self.pin_hover == Some(PinHover::Remove(i));
            let color = if fits { colors.accent } else { bad };
            disc(*p, color, if removing { 0.2 } else { 0.7 });
        }
        match &self.pin_hover {
            Some(PinHover::Add(p)) => disc(*p, colors.accent, 0.25),
            Some(PinHover::Bad(p, _)) => disc(*p, bad, 0.25),
            _ => {}
        }
    }

    /// Tape measure: a line from where it starts to where it measures.
    fn paint_tape(&self, ui: &egui::Ui, rect: Rect) {
        use egui::Stroke;
        let Some((from, to)) = self.tools.tape else {
            return;
        };
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        if let (Some(a), Some(b)) = (pos(from), pos(to)) {
            let painter = ui.painter_at(rect);
            let color = theme::Colors::of(ui.ctx().theme()).icon;
            painter.line_segment([a, b], Stroke::new(1.5, color));
            painter.circle_stroke(a, 3.0, Stroke::new(1.5, color));
        }
    }

    /// Scale: the fixed center and the dragged reference point.
    fn paint_scale_handles(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Color32, Stroke};
        let (center, reference) = match self.tools.pending {
            Some(Pending::Scale { center, reference }) => (center, reference),
            Some(Pending::ScaleBy { center, .. }) => (center, None),
            _ => return,
        };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let color = Color32::from_rgb(200, 0, 200);
        if let Some(c) = pos(center) {
            painter.circle_stroke(c, 5.0, Stroke::new(2.0, color));
            let by = matches!(self.tools.pending, Some(Pending::ScaleBy { .. }));
            if let Some(p) = self.mouse(ui).filter(|_| by) {
                let line = Stroke::new(1.0, color);
                painter.extend(egui::Shape::dashed_line(&[c, p], line, 6.0, 4.0));
            }
            if let Some(r) = reference.and_then(pos) {
                painter.line_segment([c, r], Stroke::new(1.0, color));
                let handle = Rect::from_center_size(r, Vec2::splat(8.0));
                painter.rect_filled(handle, 0.0, color);
            }
        }
    }

    /// Inference marker, dashed guides and tooltip.
    fn paint_inference(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Color32, Shape, Stroke};
        let Some(i) = self.inference else { return };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let dashed = |a: DVec3, b: DVec3, color: Color32| {
            if let (Some(a), Some(b)) = (pos(a), pos(b)) {
                painter.extend(Shape::dashed_line(
                    &[a, b],
                    Stroke::new(1.5, color),
                    6.0,
                    4.0,
                ));
            }
        };
        let (_, start) = self.tools.constraint();
        match i.kind {
            InferenceKind::OnAxis { axis, from_start } => {
                let origin = start.filter(|_| from_start).unwrap_or(DVec3::ZERO);
                dashed(origin, i.point, axis_color(axis));
            }
            InferenceKind::OnLine => {
                if let Some(s) = start {
                    dashed(s, i.point, Color32::from_rgb(200, 0, 200));
                }
            }
            _ => {}
        }
        if let Some(from) = i.from {
            dashed(from, i.point, theme::Colors::of(ui.ctx().theme()).muted);
        }

        // Circle centers under the cursor: a small cross in a ring.
        let center_color = Color32::from_rgb(230, 160, 0);
        for c in &self.circle_centers {
            if let Some(p) = pos(*c) {
                let stroke = Stroke::new(1.5, center_color);
                painter.circle_stroke(p, 4.0, stroke);
                painter.line_segment([p - Vec2::X * 7.0, p + Vec2::X * 7.0], stroke);
                painter.line_segment([p - Vec2::Y * 7.0, p + Vec2::Y * 7.0], stroke);
            }
        }

        if let Some(p) = pos(i.point) {
            let outline = Stroke::new(1.0, Color32::from_gray(20));
            match i.kind {
                InferenceKind::Endpoint => {
                    painter.circle(p, 5.0, Color32::from_rgb(0, 170, 0), outline);
                }
                InferenceKind::Midpoint => {
                    painter.circle(p, 5.0, Color32::from_rgb(0, 190, 220), outline);
                }
                InferenceKind::Origin | InferenceKind::Center => {
                    painter.circle(p, 5.0, Color32::from_rgb(230, 160, 0), outline);
                }
                InferenceKind::OnEdge => {
                    let r = Rect::from_center_size(p, Vec2::splat(9.0));
                    painter.rect_filled(r, 0.0, Color32::from_rgb(220, 30, 30));
                    painter.rect_stroke(r, 0.0, outline, egui::StrokeKind::Outside);
                }
                InferenceKind::OnFace => {
                    let d = 5.5;
                    let pts = vec![
                        p + Vec2::new(0.0, -d),
                        p + Vec2::new(d, 0.0),
                        p + Vec2::new(0.0, d),
                        p + Vec2::new(-d, 0.0),
                    ];
                    painter.add(Shape::convex_polygon(
                        pts,
                        Color32::from_rgb(40, 80, 230),
                        outline,
                    ));
                }
                _ => {}
            }
        }

        let cursor = self.mouse(ui);
        if let (Some(label), Some(c)) = (i.kind.label(), cursor) {
            let colors = theme::Colors::of(ui.ctx().theme());
            let galley = painter.layout_no_wrap(
                lang::translate(label).to_string(),
                egui::FontId::proportional(12.0),
                colors.text,
            );
            let at = c + Vec2::new(14.0, -10.0 - galley.size().y);
            let bg = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(7.0, 3.0));
            painter.rect(
                bg,
                4.0,
                colors.card,
                Stroke::new(1.0, colors.card_border),
                egui::StrokeKind::Inside,
            );
            painter.galley(at, galley, colors.text);
        }
    }
}

/// The live value next to the cursor: accent pill, monospace.
fn value_chip(ui: &egui::Ui, colors: &theme::Colors, at: Pos2, text: String) {
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(12.0), colors.on_accent);
    let bg = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(7.0, 3.0));
    painter.rect_filled(bg, 4.0, colors.accent);
    painter.galley(at, galley, colors.on_accent);
}

fn axis_color(axis: Axis) -> egui::Color32 {
    match axis {
        Axis::X => egui::Color32::from_rgb(220, 30, 30),
        Axis::Y => egui::Color32::from_rgb(20, 160, 20),
        Axis::Z => egui::Color32::from_rgb(30, 60, 230),
    }
}

/// A rectangle on the section plane, a little larger than the box `lo`–`hi`.
fn section_frame(s: &Section, lo: DVec3, hi: DVec3) -> [DVec3; 4] {
    let (u, v) = drawing_axes(s.normal, None).expect("the normal has unit length");
    let center = (lo + hi) / 2.0;
    let on_plane = center - s.normal * s.height(center);
    let half = (hi - lo) / 2.0;
    let margin = 0.08 * (hi - lo).length();
    // How far the box reaches along each axis of the plane.
    let (a, b) = (
        u * (half.dot(u.abs()) + margin),
        v * (half.dot(v.abs()) + margin),
    );
    [
        on_plane - a - b,
        on_plane + a - b,
        on_plane + a + b,
        on_plane - a + b,
    ]
}

/// The open Group's box: its bounds grown by `margin` on every side.
fn add_box(geometry: &mut SceneGeometry, lo: DVec3, hi: DVec3, margin: f64) {
    let (lo, hi) = (lo - DVec3::splat(margin), hi + DVec3::splat(margin));
    let corner = |i: usize| {
        DVec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    let color = [0.45, 0.47, 0.52, 1.0];
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                geometry.add_line(corner(i), corner(i | bit), color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_frame_lies_on_the_plane_around_the_model() {
        let (lo, hi) = (DVec3::ZERO, DVec3::new(10.0, 20.0, 30.0));
        for normal in [DVec3::Z, DVec3::NEG_X, DVec3::new(1.0, 2.0, 3.0)] {
            let s = Section::new(DVec3::new(100.0, 0.0, 5.0), normal).unwrap();
            let frame = section_frame(&s, lo, hi);
            assert!(frame.iter().all(|p| s.height(*p).abs() < 1e-9));
        }
        let s = Section::new(DVec3::Z * 5.0, DVec3::Z).unwrap();
        let [a, _, c, _] = section_frame(&s, lo, hi);
        assert!(a.x < 0.0 && a.y < 0.0 && c.x > 10.0 && c.y > 20.0);
    }
}
