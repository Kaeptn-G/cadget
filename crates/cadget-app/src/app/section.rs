//! The section view and cutting along it, with pins.

use super::*;

impl CadgetApp {
    /// The box around all visible Bodies.
    pub(super) fn visible_bounds(scene: &Scene) -> Option<(DVec3, DVec3)> {
        let ids: Vec<EntityId> = scene.visible_bodies().map(|b| b.id).collect();
        cadget_core::measure::bounds(scene, &ids)
    }

    /// Puts the section plane across `axis` through the middle of the
    /// selected Bodies, else of the model,
    /// hiding the side towards the viewer. Returns whether there is a model.
    pub(super) fn section_across(&mut self, axis: Axis) -> bool {
        let selected = self.cut_targets();
        let bounds = {
            let session = self.session();
            let scene = session.doc.scene();
            cadget_core::measure::bounds(scene, &selected).or_else(|| Self::visible_bounds(scene))
        };
        let Some((lo, hi)) = bounds else {
            self.status = tr!("no visible body to look into").into();
            return false;
        };
        let to_viewer = self.camera.eye() - self.camera.target;
        // Seen from the side a horizontal plane hides the top.
        let normal = match axis.dir().dot(to_viewer) < -1e-9 * to_viewer.length() {
            true => -axis.dir(),
            false => axis.dir(),
        };
        self.tools.section = Section::new((lo + hi) / 2.0, normal);
        self.tools.section_pins.clear();
        true
    }

    /// The Section tool; turns the section view on if it is off.
    pub(super) fn start_section(&mut self) {
        self.cancel();
        if self.tools.section.is_some() || self.section_across(Axis::Z) {
            self.set_tool(ToolKind::Section);
        }
    }

    pub(super) fn close_section(&mut self) {
        self.cancel();
        self.tools.section = None;
        self.tools.section_pins.clear();
        if self.tools.tool == ToolKind::Section {
            self.set_tool(ToolKind::Select);
        }
        self.status = tr!("section view off").into();
    }

    /// The Section key: the section view with its tool; with the tool active, off again.
    pub(super) fn section_key(&mut self) {
        if self.tools.tool == ToolKind::Section && self.tools.section.is_some() {
            self.close_section();
        } else {
            self.start_section();
        }
    }

    /// The selected Bodies and Groups: what a cut works on, if there are any.
    pub(super) fn cut_targets(&self) -> Vec<EntityId> {
        let session = self.session();
        let scene = session.doc.scene();
        self.selection
            .iter()
            .copied()
            .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
            .collect()
    }

    /// Whether a pin at `at` fits beside `others`, else why not.
    pub(super) fn check_pin(&self, at: DVec3, others: &[DVec3]) -> Result<(), String> {
        let Some((_, material)) = &self.cut_material else {
            return Err(tr!("nothing is cut here").into());
        };
        let targets = self.cut_targets();
        let session = self.session();
        let scene = session.doc.scene();
        let body = material.pin_body(scene, at, &self.settings.pins, others)?;
        if !targets.is_empty() && !scene.bodies_in(&targets).contains(&body) {
            return Err(tr!("this body is not selected, so it is not cut").into());
        }
        Ok(())
    }

    /// Brings `cut_material` up to date. Not while the plane moves: it would
    /// snap to itself.
    pub(super) fn update_cut_material(&mut self) {
        let Some(section) = self
            .tools
            .section
            .filter(|_| !matches!(self.tools.pending, Some(Pending::Section { .. })))
        else {
            self.cut_material = None;
            return;
        };
        let session = lock_session(&self.session);
        let revision = session.doc.revision();
        let fresh = self
            .cut_material
            .as_ref()
            .is_some_and(|(r, m)| *r == revision && m.section == section);
        if !fresh {
            let material = CutMaterial::new(section, session.doc.scene().visible_bodies());
            self.cut_material = Some((revision, material));
        }
    }

    /// What a click at `ray` does with the Section tool's Pins.
    pub(super) fn pin_hover_at(&self, ray: &Ray) -> Option<PinHover> {
        let s = self.tools.section?;
        let under = ray.hit_plane(s.point, s.normal)?;
        let pins = self.tools.pins();
        let r = self.settings.pins.hole_radius();
        if let Some(i) = pins.iter().position(|p| p.distance(under) <= r) {
            return Some(PinHover::Remove(i));
        }
        // On cut material only, not where something lies in front of the plane.
        self.hover_cut?;
        let plane = DrawPlane::new(s.normal);
        let free = s.project(plane.snap(under));
        let snapped = self.inference.map_or(free, |i| {
            if i.kind.is_exact() {
                i.point
            } else {
                plane.snap(i.point)
            }
        });
        let snapped = s.project(snapped);
        // An Edge nearby attracts the cursor to where no pin fits.
        [snapped, free]
            .into_iter()
            .find(|p| self.check_pin(*p, &pins).is_ok())
            .map(PinHover::Add)
            .or_else(|| {
                let why = self.check_pin(free, &pins).err()?;
                Some(PinHover::Bad(free, why))
            })
    }

    /// A click with the Section tool's Pins.
    pub(super) fn pin_click(&mut self) {
        match self.pin_hover.take() {
            Some(PinHover::Add(p)) => self.tools.section_pins.push(p),
            Some(PinHover::Remove(i)) => {
                self.tools.section_pins.remove(i);
            }
            Some(PinHover::Bad(_, why)) => {
                self.status = tr!("no pin here: {error}", error = lang::message(why));
                return;
            }
            None => {
                self.status = tr!("click cut material to set a pin").into();
                return;
            }
        }
        self.status = match self.tools.section_pins.len() {
            0 => tr!("no pins").into(),
            1 => tr!("1 pin · Cut makes the holes and the pin").into(),
            n => tr!("{n} pins · Cut makes the holes and the pins", n = n),
        };
    }

    /// Shows the other side of the section plane.
    pub(super) fn flip_section(&mut self) {
        self.cancel();
        if let Some(s) = &mut self.tools.section {
            s.normal = -s.normal;
        }
    }

    /// Cuts the selected Bodies, or all visible ones, along the section
    /// plane. The section view ends, so that both parts can be seen, and the
    /// parts become the selection.
    pub(super) fn cut_at_section(&mut self) {
        self.cancel();
        let Some(s) = self.tools.section else { return };
        let at: Vec<[f64; 3]> = self.tools.pins().iter().map(|p| p.to_array()).collect();
        let size = self.settings.pins;
        let pins = at.len();
        let cmd = Command::Cut(Cut {
            ids: self.cut_targets(),
            point: s.point.to_array(),
            normal: Some(s.normal.to_array()),
            pins: (pins > 0).then_some(Pins {
                at,
                diameter: Some(size.diameter),
                depth: Some(size.depth),
                clearance: Some(size.clearance),
            }),
        });
        let Some(out) = self.execute(cmd) else {
            return;
        };
        let mut parts: Vec<EntityId> = Vec::new();
        {
            let session = self.session();
            let scene = session.doc.scene();
            // The pins come last and are not part of what was cut.
            let created = &out.created[..out.created.len() - pins];
            for id in out.modified.iter().chain(created) {
                if let Some(id) = scene.child_of_context(*id, self.open_group)
                    && !parts.contains(&id)
                {
                    parts.push(id);
                }
            }
        }
        self.tools.section = None;
        self.tools.section_pins.clear();
        self.tools.section_mode = SectionMode::Move;
        self.set_tool(ToolKind::Select);
        self.selection = parts;
        let what = match out.modified.len() {
            1 => tr!("cut 1 body in two · both parts are selected").into(),
            n => tr!("cut {n} bodies in two · the parts are selected", n = n),
        };
        self.status = match pins {
            0 => what,
            1 => format!("{what} · {}", tr!("the pin lies beside them")),
            n => format!("{what} · {}", tr!("{n} pins lie beside them", n = n)),
        };
    }
}
