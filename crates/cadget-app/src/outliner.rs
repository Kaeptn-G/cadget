//! The outliner: the tree of Groups and Bodies beside the viewport.
//!
//! It draws a snapshot of the scene's tree and reports what the user did
//! as [`Action`]s; the app turns them into Commands, so the outliner never
//! changes the scene itself.

use cadget_core::{BodyKind, Color, EntityId, Scene};
use eframe::egui::{self, Key, RichText, Sense};

use crate::color_choice;
use crate::icons::{self, Icon, PaintIcon};
use crate::lang::{message, tr};
use crate::theme::Colors;

/// One Group or Body in the tree.
pub struct Node {
    pub id: EntityId,
    pub name: String,
    pub is_group: bool,
    /// A Mesh Body (only triangles, no push/pull).
    pub is_mesh: bool,
    /// Why a Body is not Manifold.
    pub issue: Option<String>,
    /// The different colors of the Body, or of those in the Group.
    pub colors: Vec<Option<Color>>,
    /// The Group it is in.
    pub parent: Option<EntityId>,
    /// Its own hidden flag.
    pub hidden: bool,
    /// False if it or a Group around it is hidden.
    pub visible: bool,
    pub children: Vec<Node>,
}

/// What the user did in the outliner.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Clicked an entry (with the click's modifiers).
    Select(EntityId, egui::Modifiers),
    /// Open a Group for editing.
    Open(EntityId),
    Ungroup(EntityId),
    SetVisible(EntityId, bool),
    Rename(EntityId, String),
    SetColor(EntityId, Option<Color>),
    Repair(EntityId),
    /// Make a Body of each part.
    Separate(EntityId),
    Convert(EntityId, BodyKind),
    /// Dropped `dragged` onto a Group (or the top level for `None`).
    Drop {
        dragged: EntityId,
        into: Option<EntityId>,
    },
}

/// The top-level Groups and Bodies with everything inside them: Groups
/// first, each level in stored order.
pub fn tree(scene: &Scene) -> Vec<Node> {
    fn node(scene: &Scene, id: EntityId, parent: Option<EntityId>, depth: usize) -> Option<Node> {
        if let Some(g) = scene.group(id) {
            let children: Vec<Node> = if depth < 64 {
                g.children
                    .iter()
                    .filter_map(|c| node(scene, *c, Some(id), depth + 1))
                    .collect()
            } else {
                Vec::new()
            };
            let mut colors: Vec<_> = children.iter().flat_map(|c| c.colors.clone()).collect();
            colors.sort_unstable();
            colors.dedup();
            return Some(Node {
                id,
                name: g.name.clone(),
                is_group: true,
                is_mesh: false,
                issue: None,
                colors,
                parent,
                hidden: g.hidden,
                visible: scene.is_visible(id),
                children,
            });
        }
        let b = scene.body(id)?;
        Some(Node {
            id,
            name: b.name.clone(),
            is_group: false,
            is_mesh: b.kind == BodyKind::Mesh,
            issue: b.cached().report_so_far().and_then(|r| r.describe()),
            colors: vec![b.color],
            parent,
            hidden: b.hidden,
            visible: scene.is_visible(id),
            children: Vec::new(),
        })
    }
    let top = scene
        .groups
        .iter()
        .map(|g| g.id)
        .chain(scene.bodies.iter().map(|b| b.id))
        .filter(|id| scene.parent(*id).is_none());
    top.filter_map(|id| node(scene, id, None, 0)).collect()
}

/// Outliner state the app keeps between frames.
#[derive(Default)]
pub struct Outliner {
    /// The entry being renamed and the text typed so far.
    renaming: Option<(EntityId, String)>,
}

impl Outliner {
    #[cfg(test)]
    pub fn rename(&mut self, id: EntityId, name: &str) {
        self.renaming = Some((id, name.into()));
    }

    #[cfg(test)]
    pub fn is_renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// Draws `nodes`; `selection` and `open_group` are shown highlighted.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        nodes: &[Node],
        selection: &[EntityId],
        open_group: Option<EntityId>,
        max_height: f32,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        egui::ScrollArea::vertical()
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for n in nodes {
                    self.node(ui, n, selection, open_group, &mut actions);
                }
                // Dropping below the tree moves to the top level.
                let rest = egui::vec2(ui.available_width(), 16.0);
                let (_, r) = ui.allocate_exact_size(rest, Sense::hover());
                if r.dnd_hover_payload::<EntityId>().is_some() {
                    ui.painter().rect_filled(
                        r.rect,
                        2.0,
                        ui.visuals().selection.bg_fill.gamma_multiply(0.2),
                    );
                }
                if let Some(d) = r.dnd_release_payload::<EntityId>() {
                    actions.push(Action::Drop {
                        dragged: *d,
                        into: None,
                    });
                }
            });
        actions
    }

    fn node(
        &mut self,
        ui: &mut egui::Ui,
        n: &Node,
        selection: &[EntityId],
        open_group: Option<EntityId>,
        actions: &mut Vec<Action>,
    ) {
        if n.is_group {
            let id = ui.make_persistent_id(("outliner", n.id.0));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true)
                .show_header(ui, |ui| self.row(ui, n, selection, open_group, actions))
                .body(|ui| {
                    for c in &n.children {
                        self.node(ui, c, selection, open_group, actions);
                    }
                });
        } else {
            ui.horizontal(|ui| {
                ui.add_space(ui.spacing().indent);
                self.row(ui, n, selection, open_group, actions);
            });
        }
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        n: &Node,
        selection: &[EntityId],
        open_group: Option<EntityId>,
        actions: &mut Vec<Action>,
    ) {
        let colors = Colors::of(ui.ctx().theme());
        let tip = if n.hidden { tr!("Show") } else { tr!("Hide") };
        let selected = selection.contains(&n.id);

        if let Some((id, text)) = &mut self.renaming
            && *id == n.id
        {
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(140.0));
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if r.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    actions.push(Action::Rename(n.id, text.clone()));
                }
                self.renaming = None;
            }
            return;
        }

        let icon = if n.is_group { Icon::Group } else { Icon::Body };
        let icon_color = match (selected, n.visible) {
            (true, _) => colors.accent,
            (false, true) => colors.muted,
            (false, false) => colors.disabled,
        };
        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
        let weight = if n.is_mesh { 1.3 } else { 1.8 };
        icon.paint(ui.painter(), icon_rect, icon_color, weight);
        let mut text = RichText::new(&n.name);
        if !n.visible {
            text = text.color(colors.disabled);
        }
        if selected || open_group == Some(n.id) {
            text = text.strong();
        }
        // The name fills the row up to the warning, the color and the eye.
        let trailing = if n.issue.is_some() { 76.0 } else { 54.0 };
        let width = (ui.available_width() - trailing).max(40.0);
        let mut r = ui.add(
            egui::Button::selectable(selected, text)
                // An empty right text pushes the name to the left.
                .right_text("")
                .min_size(egui::vec2(width, 22.0))
                .sense(Sense::click_and_drag()),
        );
        if n.is_mesh {
            r = r.on_hover_text(tr!("Mesh Body: move, rotate, scale and booleans only"));
        }
        if let Some(issue) = &n.issue {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
            Icon::Warning.paint(ui.painter(), rect.shrink(1.0), colors.warn, 2.0);
            resp.on_hover_text(tr!(
                "Not manifold: {issue}. Right click → Repair",
                issue = message(issue)
            ));
        }
        let dot = color_choice::dot(ui, &n.colors);
        let popup = egui::Popup::menu(&dot)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| color_choice::choice(ui, &n.colors));
        if let Some(color) = popup.and_then(|p| p.inner) {
            actions.push(Action::SetColor(n.id, color));
            egui::Popup::close_all(ui.ctx());
        }
        let eye_color = if n.hidden {
            colors.disabled
        } else {
            colors.faint
        };
        if icons::button(ui, Icon::Eye, 22.0, 16.0, eye_color, None)
            .on_hover_text(tip)
            .clicked()
        {
            actions.push(Action::SetVisible(n.id, n.hidden));
        }
        r.dnd_set_drag_payload(n.id);
        // Dropping onto a Group puts it inside; onto a Body, next to it.
        let into = if n.is_group { Some(n.id) } else { n.parent };
        if r.dnd_hover_payload::<EntityId>()
            .is_some_and(|d| *d != n.id)
        {
            ui.painter().rect_stroke(
                r.rect,
                2.0,
                ui.visuals().selection.stroke,
                egui::StrokeKind::Inside,
            );
        }
        if let Some(d) = r.dnd_release_payload::<EntityId>()
            && *d != n.id
        {
            actions.push(Action::Drop { dragged: *d, into });
        }
        if r.double_clicked() {
            self.renaming = Some((n.id, n.name.clone()));
        } else if r.clicked() {
            actions.push(Action::Select(n.id, ui.input(|i| i.modifiers)));
        }
        r.context_menu(|ui| {
            if ui.button(tr!("Rename")).clicked() {
                self.renaming = Some((n.id, n.name.clone()));
                ui.close();
            }
            if n.is_group {
                if ui.button(tr!("Open group")).clicked() {
                    actions.push(Action::Open(n.id));
                    ui.close();
                }
                if ui.button(tr!("Ungroup")).clicked() {
                    actions.push(Action::Ungroup(n.id));
                    ui.close();
                }
            }
            if ui.button(tip).clicked() {
                actions.push(Action::SetVisible(n.id, n.hidden));
                ui.close();
            }
            if !n.is_group {
                ui.separator();
                if ui.button(tr!("Repair")).clicked() {
                    actions.push(Action::Repair(n.id));
                    ui.close();
                }
                if ui.button(tr!("Separate into parts")).clicked() {
                    actions.push(Action::Separate(n.id));
                    ui.close();
                }
                let (label, to) = if n.is_mesh {
                    (tr!("Convert to Editable Body"), BodyKind::Editable)
                } else {
                    (tr!("Convert to Mesh Body"), BodyKind::Mesh)
                };
                if ui.button(label).clicked() {
                    actions.push(Action::Convert(n.id, to));
                    ui.close();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{DrawRectangle, MakeGroup, PushPull, SetColor, SetVisible};
    use cadget_core::{Command, Document};

    fn cube(doc: &mut Document, x: f64) -> EntityId {
        let s = doc
            .execute(&Command::DrawRectangle(DrawRectangle {
                corner: [x, 0.0, 0.0],
                width: 1.0,
                depth: 1.0,
                ..Default::default()
            }))
            .unwrap()
            .created[0];
        doc.execute(&Command::PushPull(PushPull {
            face: s,
            distance: 1.0,
        }))
        .unwrap()
        .created[0]
    }

    #[test]
    fn tree_lists_groups_first_and_nests_children() {
        let mut doc = Document::new();
        let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 2.0));
        let g = doc
            .execute(&Command::Group(MakeGroup {
                ids: vec![b],
                name: Some("Lid".into()),
            }))
            .unwrap()
            .created[0];
        doc.execute(&Command::SetVisible(SetVisible {
            ids: vec![g],
            visible: false,
        }))
        .unwrap();
        let t = tree(doc.scene());
        assert_eq!(t.iter().map(|n| n.id).collect::<Vec<_>>(), vec![g, a]);
        assert!(t[0].is_group && t[0].hidden && !t[0].visible);
        assert_eq!(t[0].name, "Lid");
        let child = &t[0].children[0];
        assert_eq!((child.id, child.parent), (b, Some(g)));
        assert!(!child.hidden && !child.visible, "hidden by its Group");
        assert!(t[1].visible && t[1].children.is_empty());
    }

    #[test]
    fn a_group_shows_the_different_colors_in_it() {
        let mut doc = Document::new();
        let ids: Vec<_> = [0.0, 2.0, 4.0].map(|x| cube(&mut doc, x)).into();
        let red = Some(Color([217, 43, 43]));
        for ids in [vec![ids[0]], vec![ids[2]]] {
            let set = SetColor { ids, color: red };
            doc.execute(&Command::SetColor(set)).unwrap();
        }
        let group = MakeGroup { ids, name: None };
        doc.execute(&Command::Group(group)).unwrap();
        let t = tree(doc.scene());
        assert_eq!(t[0].colors, [None, red]);
        assert_eq!(t[0].children[0].colors, [red]);
    }
}
