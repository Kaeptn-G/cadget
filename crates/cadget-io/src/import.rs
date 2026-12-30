//! Adding what a file holds to a Document.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{Boolean, Delete, ImportMesh, MakeGroup, Rename, SetVisible};
use cadget_core::import::snap;
use cadget_core::{Command, CommandError, DVec3, Document, EntityId};

/// What a file holds, ready to be added to a Document.
#[derive(Clone, Debug)]
pub struct Import {
    /// For what has no name of its own.
    pub(crate) name: String,
    /// Each becomes a Body or a Group.
    pub(crate) roots: Vec<Node>,
    /// Whether triangles were painted in several colors, of which only the
    /// main one is left.
    pub simplified: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Node {
    Group {
        name: Option<String>,
        children: Vec<Node>,
    },
    Part {
        name: Option<String>,
        mesh: ImportMesh,
        role: Role,
    },
}

/// What a part is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Solid,
    /// Taken away from the solid parts of its object.
    Negative,
    /// Only for the slicer: where settings differ or supports go.
    Aside,
}

/// What [`Import::add`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Added {
    /// The new Bodies and Groups that are in no other new Group.
    pub top: Vec<EntityId>,
    /// How many negative volumes were subtracted.
    pub subtracted: usize,
    /// How many could not be, and are hidden Bodies now.
    pub not_subtracted: usize,
    /// How many Bodies are hidden because they are only for the slicer.
    pub aside: usize,
}

impl From<ImportMesh> for Import {
    /// One Body, or with `separate` one for each closed part.
    fn from(mut mesh: ImportMesh) -> Self {
        let name = mesh.name.take();
        Import {
            name: name.unwrap_or_else(|| "Imported body".into()),
            roots: vec![Node::Part {
                name: None,
                mesh,
                role: Role::Solid,
            }],
            simplified: false,
        }
    }
}

impl Node {
    /// With `name`, if there is one: it counts more than its own.
    pub(crate) fn named(mut self, new: Option<String>) -> Self {
        let (Node::Group { name, .. } | Node::Part { name, .. }) = &mut self;
        if new.is_some() {
            *name = new;
        }
        self
    }

    fn each_mesh(&self, f: &mut impl FnMut(&ImportMesh, Role)) {
        match self {
            Node::Group { children, .. } => children.iter().for_each(|c| c.each_mesh(f)),
            Node::Part { mesh, role, .. } => f(mesh, *role),
        }
    }

    fn each_solid_mut(&mut self, f: &mut impl FnMut(&mut ImportMesh)) {
        match self {
            Node::Group { children, .. } => children.iter_mut().for_each(|c| c.each_solid_mut(f)),
            Node::Part { mesh, role, .. } if *role == Role::Solid => f(mesh),
            Node::Part { .. } => {}
        }
    }
}

impl Import {
    /// How many closed parts it holds, if a single mesh holds several; else 1.
    /// The parts of an object that the file tells apart itself are no question.
    pub fn part_count(&self) -> usize {
        let (mut all, mut several) = (0, false);
        for root in &self.roots {
            root.each_mesh(&mut |mesh, role| {
                if role == Role::Solid {
                    let n = mesh.part_count();
                    all += n;
                    several |= n > 1;
                }
            });
        }
        if several { all } else { 1 }
    }

    /// Whether every closed part of a mesh becomes a Body of its own.
    pub fn set_separate(&mut self, separate: bool) {
        for root in &mut self.roots {
            root.each_solid_mut(&mut |mesh| mesh.separate = separate);
        }
    }

    /// Adds it as one undo step. Unless `keep_position` is set, all of it
    /// together is centred on the origin and placed on the ground.
    pub fn add(&self, doc: &mut Document, keep_position: bool) -> Result<Added, CommandError> {
        let offset = match keep_position {
            true => DVec3::ZERO,
            false => self.offset(),
        };
        doc.transaction(|doc| {
            let mut added = Added::default();
            for root in &self.roots {
                let mut parts = Parts::default();
                let tree = self.add_meshes(doc, root, offset, &mut parts)?;
                added.aside += parts.aside.len();
                for negative in parts.negative {
                    if subtract(doc, &parts.solid, negative).is_ok() {
                        added.subtracted += 1;
                    } else {
                        added.not_subtracted += 1;
                        parts.aside.push(negative);
                    }
                }
                if !parts.aside.is_empty() {
                    doc.execute(&Command::SetVisible(SetVisible {
                        ids: parts.aside,
                        visible: false,
                    }))?;
                }
                added.top.extend(make_groups(doc, tree, &self.name)?);
            }
            Ok(added)
        })
    }

    /// What puts it on the ground around the origin. Hidden parts do not count
    /// unless there are no others.
    fn offset(&self) -> DVec3 {
        let bounds = |solid: bool| {
            let mut b = (DVec3::INFINITY, DVec3::NEG_INFINITY);
            for root in &self.roots {
                root.each_mesh(&mut |mesh, role| {
                    if (role == Role::Solid) == solid {
                        let vertices = mesh.vertices.iter().map(|v| DVec3::from_array(*v));
                        b = vertices.fold(b, |(lo, hi), v| (lo.min(v), hi.max(v)));
                    }
                });
            }
            b
        };
        let (lo, hi) = Some(bounds(true))
            .filter(|(lo, _)| lo.is_finite())
            .unwrap_or_else(|| bounds(false));
        -DVec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, lo.z).map(snap)
    }

    /// Adds the Bodies, without Groups.
    fn add_meshes(
        &self,
        doc: &mut Document,
        node: &Node,
        offset: DVec3,
        parts: &mut Parts,
    ) -> Result<Tree, CommandError> {
        match node {
            Node::Group { name, children } => {
                let children = (children.iter())
                    .map(|c| self.add_meshes(doc, c, offset, parts))
                    .collect::<Result<_, _>>()?;
                Ok(Tree::Group(name.clone(), children))
            }
            Node::Part { name, mesh, role } => {
                let name = name.as_ref().unwrap_or(&self.name);
                let mut mesh = mesh.clone();
                mesh.name = Some(name.clone());
                mesh.keep_position = true;
                for v in &mut mesh.vertices {
                    *v = (DVec3::from_array(*v) + offset).to_array();
                }
                let created = doc.execute(&Command::ImportMesh(mesh));
                let created = created
                    .map_err(|e| CommandError::Invalid(format!("cannot import '{name}': {e}")))?
                    .created;
                let list = match role {
                    Role::Solid => &mut parts.solid,
                    Role::Negative => &mut parts.negative,
                    Role::Aside => &mut parts.aside,
                };
                let bodies = created.iter().filter(|id| doc.scene().body(**id).is_some());
                list.extend(bodies);
                Ok(Tree::Made(created[0]))
            }
        }
    }
}

/// The Bodies of one object by their [`Role`].
#[derive(Default)]
struct Parts {
    solid: Vec<EntityId>,
    negative: Vec<EntityId>,
    aside: Vec<EntityId>,
}

/// A [`Node`] whose Bodies are there.
enum Tree {
    Made(EntityId),
    Group(Option<String>, Vec<Tree>),
}

/// Takes `negative` away from each of `solid` that it reaches, and deletes it.
/// Changes nothing if that fails for one of them, or it reaches none.
fn subtract(
    doc: &mut Document,
    solid: &[EntityId],
    negative: EntityId,
) -> Result<(), CommandError> {
    let bounds = |doc: &Document, id| {
        let vertices = doc.scene().body(id).into_iter();
        let vertices = vertices.flat_map(|b| &b.mesh.vertices);
        vertices.fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        })
    };
    let (lo, hi) = bounds(doc, negative);
    let mut reached = solid.to_vec();
    reached.retain(|id| {
        let (from, to) = bounds(doc, *id);
        lo.cmplt(to).all() && from.cmplt(hi).all()
    });
    if reached.is_empty() {
        return Err(CommandError::Invalid("nothing to subtract from".into()));
    }
    doc.transaction(|doc| {
        for target in reached {
            doc.execute(&Command::Boolean(Boolean {
                op: BooleanOp::Subtract,
                target,
                tool: negative,
                also: Vec::new(),
                keep_tool: true,
                colors: Default::default(),
            }))?;
        }
        doc.execute(&Command::Delete(Delete { id: negative }))?;
        Ok(())
    })
}

/// Makes the Groups and returns the id of the whole, if anything is left of
/// it. One thing alone needs no Group; it takes over the name. A Group without
/// one is called `unnamed`.
fn make_groups(
    doc: &mut Document,
    tree: Tree,
    unnamed: &str,
) -> Result<Option<EntityId>, CommandError> {
    let (name, children) = match tree {
        Tree::Made(id) => {
            let scene = doc.scene();
            let there = scene.body(id).is_some() || scene.group(id).is_some();
            return Ok(there.then_some(id));
        }
        Tree::Group(name, children) => (name, children),
    };
    let mut ids = Vec::new();
    for child in children {
        ids.extend(make_groups(doc, child, unnamed)?);
    }
    if ids.len() > 1 {
        let name = Some(name.unwrap_or_else(|| unnamed.into()));
        let group = Command::Group(MakeGroup { ids, name });
        return Ok(doc.execute(&group)?.created.first().copied());
    }
    if let (Some(&id), Some(name)) = (ids.first(), name) {
        doc.execute(&Command::Rename(Rename { id, name }))?;
    }
    Ok(ids.first().copied())
}
