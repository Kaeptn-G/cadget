//! The section view and cutting along it, with pins.

use super::*;

impl CadgetApp {
    /// Puts the section plane across `axis` through the middle of the Bodies
    /// it opens, hiding the side towards the viewer.
    pub(super) fn section_across(&mut self, axis: Axis) {
        let bounds = {
            let session = self.session();
            cadget_core::measure::bounds(session.doc.scene(), &self.tools.section_bodies)
        };
        let Some((lo, hi)) = bounds else {
            return;
        };
        let to_viewer = self.camera.eye() - self.camera.target;
        // Seen from the side a horizontal plane hides the top.
        let normal = match axis.dir().dot(to_viewer) < -1e-9 * to_viewer.length() {
            true => -axis.dir(),
            false => axis.dir(),
        };
        self.tools.section = Section::new((lo + hi) / 2.0, normal);
        self.tools.section_pins.clear();
    }

    /// The Section tool. It opens the selected Bodies, or those of a section
    /// view that was kept; without any the first click chooses one.
    pub(super) fn start_section(&mut self) {
        if self.session().doc.scene().visible_bodies().next().is_none() {
            self.status = tr!("no visible body to look into").into();
            return;
        }
        if self.cut_targets().is_empty() {
            self.selection = self.tools.section_bodies.clone();
        }
        self.set_tool(ToolKind::Section);
        self.sync_section();
    }

    /// While the Section tool is in use, the section opens what is selected,
    /// however that came about. With another tool a view that was kept ends
    /// once its Bodies are gone.
    pub(super) fn sync_section(&mut self) {
        if self.tools.tool != ToolKind::Section {
            if self.tools.section.is_some() {
                let left = {
                    let session = self.session();
                    session.doc.scene().bodies_in(&self.tools.section_bodies)
                };
                if left.is_empty() {
                    self.tools.end_section();
                }
            }
            return;
        }
        let chosen = self.cut_targets();
        if chosen == self.tools.section_bodies && self.tools.section.is_some() != chosen.is_empty()
        {
            return;
        }
        let old = std::mem::replace(&mut self.tools.section_bodies, chosen);
        let new = &self.tools.section_bodies;
        if self.tools.section.is_some() && new.iter().any(|id| old.contains(id)) {
            return;
        }
        // Something else: the plane goes through its middle, across the same axis.
        self.cancel();
        let axis = self.tools.section.and_then(|s| Axis::of(s.normal));
        self.tools.section = None;
        self.tools.section_pins.clear();
        self.tools.section_mode = SectionMode::Move;
        self.section_across(axis.unwrap_or(Axis::Z));
        self.status = self.tools.section_hint();
    }

    /// Whether a click with the Section tool chooses a Body: the first one,
    /// or more with Ctrl or Shift.
    pub(super) fn chooses_cut_body(&self) -> bool {
        let m = self.modifiers;
        self.tools.tool == ToolKind::Section
            && self.tools.pending.is_none()
            && (self.tools.section.is_none() || m.command || m.shift)
    }

    pub(super) fn close_section(&mut self) {
        self.cancel();
        self.tools.end_section();
        if self.tools.tool == ToolKind::Section {
            self.set_tool(ToolKind::Select);
        }
        self.status = tr!("section view off").into();
    }

    /// The Section key: the section view with its tool; with the tool active, off again.
    pub(super) fn section_key(&mut self) {
        if self.tools.tool == ToolKind::Section {
            self.close_section();
        } else {
            self.start_section();
        }
    }

    /// The selected Bodies and Groups: what the Section tool works on.
    pub(super) fn cut_targets(&self) -> Vec<EntityId> {
        let session = self.session();
        let scene = session.doc.scene();
        self.selection
            .iter()
            .copied()
            .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
            .collect()
    }

    /// Selects the Body under the cursor, or its Group, for the section.
    pub(super) fn choose_cut_body(&mut self) {
        let ids: Vec<EntityId> = self.cut_body_at_cursor().into_iter().collect();
        if ids.is_empty() {
            self.status = self.tools.section_hint();
            return;
        }
        self.select(&ids, self.modifiers);
        self.status = tr!("only the selected bodies are cut · Ctrl + click adds more, Shift + click takes one away").into();
        self.sync_section();
    }

    /// What [`Self::choose_cut_body`] would select.
    pub(super) fn cut_body_at_cursor(&self) -> Option<EntityId> {
        let body = self.hovered_body()?;
        let session = self.session();
        session.doc.scene().child_of_context(body, self.open_group)
    }

    /// Whether a pin at `at` fits beside `others`, else why not.
    pub(super) fn check_pin(&self, at: DVec3, others: &[DVec3]) -> Result<(), String> {
        let Some((.., material)) = &self.cut_material else {
            return Err(tr!("nothing is cut here").into());
        };
        let session = self.session();
        let scene = session.doc.scene();
        material.pin_body(scene, at, &self.settings.pins, others)?;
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
        let scene = session.doc.scene();
        let opened = scene.bodies_in(&self.tools.section_bodies);
        let fresh = self
            .cut_material
            .as_ref()
            .is_some_and(|(r, ids, m)| *r == revision && *ids == opened && m.section == section);
        if !fresh {
            let bodies = scene.visible_bodies().filter(|b| opened.contains(&b.id));
            let material = CutMaterial::new(section, bodies);
            self.cut_material = Some((revision, opened, material));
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

    /// Cuts the Bodies the section opens along its plane. The section view ends, so that both parts can be seen, and the
    /// parts become the selection.
    pub(super) fn cut_at_section(&mut self) {
        self.cancel();
        let Some(s) = self.tools.section else { return };
        let at: Vec<[f64; 3]> = self.tools.pins().iter().map(|p| p.to_array()).collect();
        let size = self.settings.pins;
        let pins = at.len();
        let cmd = Command::Cut(Cut {
            ids: self.tools.section_bodies.clone(),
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
        self.tools.end_section();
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
