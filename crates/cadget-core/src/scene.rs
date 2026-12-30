//! The scene: loose Sketch Faces and Bodies.

use std::sync::Arc;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::color::Color;
use crate::mesh::FaceMesh;

/// Stable identifier of a Body, Face or Sketch Face, unique within a Document.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(transparent)]
pub struct EntityId(pub u64);

/// A loose planar Face that is not part of a Body yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchFace {
    pub id: EntityId,
    /// Counter-clockwise around `normal`.
    pub outline: Vec<DVec3>,
    /// Clockwise around `normal`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<DVec3>>,
    pub normal: DVec3,
}

impl SketchFace {
    /// The outline followed by every hole.
    pub fn loops(&self) -> impl Iterator<Item = &Vec<DVec3>> {
        std::iter::once(&self.outline).chain(&self.holes)
    }
}

/// A loose straight Edge that bounds no Face.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchEdge {
    pub id: EntityId,
    pub a: DVec3,
    pub b: DVec3,
}

/// A construction aid that is never printed: an infinite line through `point`
/// along `direction`, or a guide point at `point` when `direction` is `None`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub id: EntityId,
    pub point: DVec3,
    /// Unit direction of a guide line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<DVec3>,
}

/// What a Body can do: an Editable Body has polygon Faces to push/pull and
/// draw on; a Mesh Body (an organic import) is kept as triangles, one per
/// Face, and can only be transformed and used in booleans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BodyKind {
    #[default]
    Editable,
    Mesh,
}

impl BodyKind {
    fn is_editable(&self) -> bool {
        *self == BodyKind::Editable
    }
}

/// A Body's mesh is shared between undo snapshots, previews and caches;
/// change it with `Arc::make_mut` (which copies only if it is shared).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Body {
    pub id: EntityId,
    pub name: String,
    #[serde(default, skip_serializing_if = "BodyKind::is_editable")]
    pub kind: BodyKind,
    pub mesh: Arc<FaceMesh>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// `None` for the usual look, and no color in exports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

/// A named collection of Bodies and other Groups. Every Body and Group is a
/// child of at most one Group; those in none are at the top level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: EntityId,
    pub name: String,
    /// Ids of Bodies and Groups, in display order.
    pub children: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

impl PartialEq for Body {
    /// A shared mesh is equal without comparing millions of vertices.
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
            && self.name == o.name
            && self.kind == o.kind
            && self.hidden == o.hidden
            && self.color == o.color
            && (Arc::ptr_eq(&self.mesh, &o.mesh) || self.mesh == o.mesh)
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    next_id: u64,
    pub sketch: Vec<SketchFace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<SketchEdge>,
    pub bodies: Vec<Body>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
}

impl Scene {
    pub fn alloc_id(&mut self) -> EntityId {
        self.next_id += 1;
        EntityId(self.next_id)
    }

    /// The last id handed out.
    pub(crate) fn last_id(&self) -> u64 {
        self.next_id
    }

    pub fn body(&self, id: EntityId) -> Option<&Body> {
        self.bodies.iter().find(|b| b.id == id)
    }

    pub fn group(&self, id: EntityId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// True if `id` is a Body, a Sketch Face, a loose Edge, a Guide or a Group.
    pub fn contains(&self, id: EntityId) -> bool {
        self.body(id).is_some()
            || self.sketch.iter().any(|s| s.id == id)
            || self.edges.iter().any(|e| e.id == id)
            || self.guides.iter().any(|g| g.id == id)
            || self.group(id).is_some()
    }

    /// The Group that `id` is a child of.
    pub fn parent(&self, id: EntityId) -> Option<EntityId> {
        self.groups
            .iter()
            .find(|g| g.children.contains(&id))
            .map(|g| g.id)
    }

    /// `id` and the Groups around it, innermost first.
    pub fn ancestors(&self, id: EntityId) -> Vec<EntityId> {
        let mut out = Vec::new();
        let mut at = self.parent(id);
        while let Some(g) = at {
            if out.contains(&g) {
                break; // a broken file must not hang the app
            }
            out.push(g);
            at = self.parent(g);
        }
        out
    }

    /// True if `id` lies (at any depth) inside the Group `group`.
    pub fn is_inside(&self, id: EntityId, group: EntityId) -> bool {
        self.ancestors(id).contains(&group)
    }

    /// The Bodies among `ids` and inside the Groups among them, each once,
    /// in the order they are listed.
    pub fn bodies_in(&self, ids: &[EntityId]) -> Vec<EntityId> {
        fn walk(scene: &Scene, id: EntityId, out: &mut Vec<EntityId>, depth: usize) {
            if let Some(g) = scene.group(id) {
                if depth < 64 {
                    for &c in &g.children {
                        walk(scene, c, out, depth + 1);
                    }
                }
            } else if scene.body(id).is_some() && !out.contains(&id) {
                out.push(id);
            }
        }
        let mut out = Vec::new();
        for &id in ids {
            walk(self, id, &mut out, 0);
        }
        out
    }

    /// False if the Body or Group `id`, or a Group around it, is hidden.
    pub fn is_visible(&self, id: EntityId) -> bool {
        let hidden = |id| {
            self.body(id).is_some_and(|b| b.hidden) || self.group(id).is_some_and(|g| g.hidden)
        };
        !hidden(id) && !self.ancestors(id).into_iter().any(hidden)
    }

    /// The visible Bodies.
    pub fn visible_bodies(&self) -> impl Iterator<Item = &Body> {
        self.bodies.iter().filter(|b| self.is_visible(b.id))
    }

    /// The child of `context` (the top level for `None`) that is `id` or
    /// contains it; `None` if `id` lies outside `context`.
    pub fn child_of_context(&self, id: EntityId, context: Option<EntityId>) -> Option<EntityId> {
        let mut chain = vec![id];
        chain.extend(self.ancestors(id));
        match context {
            None => chain.last().copied(),
            Some(c) => {
                let i = chain.iter().position(|&x| x == c)?;
                (i > 0).then(|| chain[i - 1])
            }
        }
    }

    /// Removes children that no longer exist, then Groups left empty.
    pub fn prune_groups(&mut self) {
        loop {
            let existing: Vec<EntityId> = self
                .bodies
                .iter()
                .map(|b| b.id)
                .chain(self.groups.iter().map(|g| g.id))
                .collect();
            for g in &mut self.groups {
                g.children.retain(|c| existing.contains(c));
            }
            let before = self.groups.len();
            self.groups.retain(|g| !g.children.is_empty());
            if self.groups.len() == before {
                break;
            }
        }
    }

    /// Finds the Body owning the Face `face`.
    pub fn body_of_face(&self, face: EntityId) -> Option<&Body> {
        self.bodies
            .iter()
            .find(|b| b.mesh.face_index(face).is_some())
    }

    /// A compact, agent-friendly description of the scene.
    pub fn summary(&self) -> serde_json::Value {
        let r = |x: f64| (x * 1e4).round() / 1e4;
        let p = |v: DVec3| [r(v.x), r(v.y), r(v.z)];
        let mut summary = serde_json::json!({
            "units": "mm",
            "sketch_faces": self.sketch.iter().map(|s| {
                let mut face = serde_json::json!({
                    "id": s.id, "outline": s.outline.iter().map(|v| p(*v)).collect::<Vec<_>>(), "normal": p(s.normal),
                });
                if !s.holes.is_empty() {
                    face["holes"] = s.holes.iter()
                        .map(|h| h.iter().map(|v| p(*v)).collect::<Vec<_>>())
                        .collect();
                }
                face
            }).collect::<Vec<_>>(),
            "edges": self.edges.iter().map(|e| serde_json::json!({
                "id": e.id, "a": p(e.a), "b": p(e.b),
            })).collect::<Vec<_>>(),
            "bodies": self.bodies.iter().map(|b| {
                let (lo, hi) = b.mesh.bounds();
                let cached = b.cached();
                let report = cached.report();
                let mut body = serde_json::json!({
                    "id": b.id, "name": b.name,
                    "volume_mm3": r(cached.volume()),
                    "bounds": { "min": p(lo), "max": p(hi) },
                    "manifold": report.is_manifold(),
                });
                if let Some(issue) = report.describe() {
                    body["manifold_issue"] = issue.into();
                    let places = cached.problem_places();
                    body["problem_places"] = serde_json::json!({
                        "count": places.len(),
                        "largest": places.iter().take(10)
                            .map(|[lo, hi]| serde_json::json!({ "min": p(*lo), "max": p(*hi) }))
                            .collect::<Vec<_>>(),
                    });
                }
                if b.kind == BodyKind::Mesh {
                    // A Mesh Body may have millions of triangles: no Face list.
                    body["kind"] = "mesh".into();
                    body["triangles"] = b.mesh.faces.len().into();
                    let own: Vec<String> = (cached.face_colors().iter().flatten())
                        .map(|c| c.to_string())
                        .collect();
                    if !own.is_empty() {
                        body["face_colors"] = own.into();
                    }
                } else {
                    body["faces"] = b.mesh.faces.iter().map(|f| {
                        let mut face = serde_json::json!({
                            "id": f.id, "normal": p(b.mesh.face_normal(f)),
                            "vertices": b.mesh.face_points(f).into_iter().map(p).collect::<Vec<_>>(),
                        });
                        if !f.holes.is_empty() {
                            face["holes"] = f.holes.iter()
                                .map(|h| b.mesh.loop_points(h).into_iter().map(p).collect::<Vec<_>>())
                                .collect();
                        }
                        if let Some(c) = f.color {
                            face["color"] = c.to_string().into();
                        }
                        face
                    }).collect::<Vec<_>>().into();
                }
                if let Some(g) = self.parent(b.id) {
                    body["group"] = serde_json::json!(g);
                }
                if b.hidden {
                    body["hidden"] = true.into();
                }
                if let Some(c) = b.color {
                    body["color"] = c.to_string().into();
                }
                body
            }).collect::<Vec<_>>(),
        });
        if !self.groups.is_empty() {
            summary["groups"] = self
                .groups
                .iter()
                .map(|g| {
                    let mut group = serde_json::json!({
                        "id": g.id, "name": g.name, "children": g.children,
                    });
                    if let Some(p) = self.parent(g.id) {
                        group["group"] = serde_json::json!(p);
                    }
                    if g.hidden {
                        group["hidden"] = true.into();
                    }
                    group
                })
                .collect();
        }
        if !self.guides.is_empty() {
            summary["guides"] = self
                .guides
                .iter()
                .map(|g| {
                    let mut guide = serde_json::json!({ "id": g.id, "point": p(g.point) });
                    if let Some(d) = g.direction {
                        guide["direction"] = p(d).into();
                    }
                    guide
                })
                .collect();
        }
        summary
    }
}
