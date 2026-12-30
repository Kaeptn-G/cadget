//! Commands on Groups, names, visibility and colors.

use crate::command::{
    CommandError, MakeGroup, Outcome, Rename, SetColor, SetGroup, SetVisible, Ungroup,
};
use crate::mesh::Face;
use crate::scene::{EntityId, Group, Scene};
use std::collections::HashSet;
use std::sync::Arc;

/// Checks that `ids` is a non-empty list of distinct Bodies and Groups.
pub(super) fn bodies_or_groups(scene: &Scene, ids: &[EntityId]) -> Result<(), CommandError> {
    if ids.is_empty() {
        return Err(CommandError::Invalid("ids must not be empty".into()));
    }
    for (i, &id) in ids.iter().enumerate() {
        if ids[..i].contains(&id) {
            return Err(CommandError::Invalid(format!(
                "id {} is listed twice",
                id.0
            )));
        }
        if scene.body(id).is_none() && scene.group(id).is_none() {
            return Err(if scene.contains(id) {
                CommandError::Invalid(format!("id {} is not a Body or Group", id.0))
            } else {
                CommandError::NotFound(id)
            });
        }
    }
    Ok(())
}

/// Fails if one of `ids` lies inside a Group that is listed too.
pub(super) fn no_nested(scene: &Scene, ids: &[EntityId]) -> Result<(), CommandError> {
    for &id in ids {
        if let Some(g) = scene.ancestors(id).into_iter().find(|g| ids.contains(g)) {
            return Err(CommandError::Invalid(format!(
                "id {} lies inside Group {}, which is listed too",
                id.0, g.0
            )));
        }
    }
    Ok(())
}

pub(super) fn name_arg(name: &str) -> Result<String, CommandError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CommandError::Invalid("name must not be blank".into()));
    }
    Ok(name.to_string())
}

/// Takes `id` out of its Group, if it is in one.
pub(super) fn detach(scene: &mut Scene, id: EntityId) {
    for g in &mut scene.groups {
        g.children.retain(|c| *c != id);
    }
}

/// Puts `id` into `group` (the top level for `None`) right after `after`, or at the end.
pub(super) fn attach(
    scene: &mut Scene,
    id: EntityId,
    group: Option<EntityId>,
    after: Option<EntityId>,
) {
    let Some(g) = group.and_then(|g| scene.groups.iter_mut().find(|x| x.id == g)) else {
        return;
    };
    match after.and_then(|a| g.children.iter().position(|c| *c == a)) {
        Some(i) => g.children.insert(i + 1, id),
        None => g.children.push(id),
    }
}

pub(super) fn make_group(scene: &mut Scene, c: &MakeGroup) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    no_nested(scene, &c.ids)?;
    let name = match &c.name {
        Some(n) => name_arg(n)?,
        None => (1..)
            .map(|n| format!("Group {n}"))
            .find(|n| !scene.groups.iter().any(|g| &g.name == n))
            .expect("unbounded"),
    };
    let parent = scene.parent(c.ids[0]);
    let id = scene.alloc_id();
    let position = parent.and_then(|p| {
        scene
            .group(p)
            .and_then(|g| g.children.iter().position(|x| *x == c.ids[0]))
    });
    for &x in &c.ids {
        detach(scene, x);
    }
    scene.groups.push(Group {
        id,
        name,
        children: c.ids.clone(),
        hidden: false,
    });
    if let (Some(p), Some(i)) = (parent, position) {
        let g = scene.groups.iter_mut().find(|g| g.id == p).expect("parent");
        g.children.insert(i.min(g.children.len()), id);
    }
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

pub(super) fn ungroup(scene: &mut Scene, c: &Ungroup) -> Result<Outcome, CommandError> {
    let group = scene
        .group(c.id)
        .cloned()
        .ok_or_else(|| match scene.contains(c.id) {
            true => CommandError::Invalid(format!("id {} is not a Group", c.id.0)),
            false => CommandError::NotFound(c.id),
        })?;
    if let Some(p) = scene.parent(c.id) {
        let g = scene.groups.iter_mut().find(|g| g.id == p).expect("parent");
        let i = g.children.iter().position(|x| *x == c.id).expect("child");
        g.children.splice(i..=i, group.children.iter().copied());
    }
    scene.groups.retain(|g| g.id != c.id);
    Ok(Outcome {
        removed: vec![c.id],
        modified: group.children,
        ..Default::default()
    })
}

pub(super) fn set_group(scene: &mut Scene, c: &SetGroup) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    if let Some(g) = c.group {
        if scene.group(g).is_none() {
            return Err(match scene.contains(g) {
                true => CommandError::Invalid(format!("id {} is not a Group", g.0)),
                false => CommandError::NotFound(g),
            });
        }
        if let Some(&bad) = c.ids.iter().find(|&&x| x == g || scene.is_inside(g, x)) {
            return Err(CommandError::Invalid(format!(
                "Group {} cannot go into itself or a Group inside it",
                bad.0
            )));
        }
    }
    for &x in &c.ids {
        detach(scene, x);
        attach(scene, x, c.group, None);
    }
    Ok(Outcome {
        modified: c.ids.clone(),
        ..Default::default()
    })
}

pub(super) fn rename(scene: &mut Scene, c: &Rename) -> Result<Outcome, CommandError> {
    let name = name_arg(&c.name)?;
    if let Some(b) = scene.bodies.iter_mut().find(|b| b.id == c.id) {
        b.name = name;
    } else if let Some(g) = scene.groups.iter_mut().find(|g| g.id == c.id) {
        g.name = name;
    } else if scene.contains(c.id) {
        return Err(CommandError::Invalid(format!(
            "id {} is not a Body or Group",
            c.id.0
        )));
    } else {
        return Err(CommandError::NotFound(c.id));
    }
    Ok(Outcome {
        modified: vec![c.id],
        ..Default::default()
    })
}

pub(super) fn set_visible(scene: &mut Scene, c: &SetVisible) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    for b in scene.bodies.iter_mut().filter(|b| c.ids.contains(&b.id)) {
        b.hidden = !c.visible;
    }
    for g in scene.groups.iter_mut().filter(|g| c.ids.contains(&g.id)) {
        g.hidden = !c.visible;
    }
    Ok(Outcome {
        modified: c.ids.clone(),
        ..Default::default()
    })
}

/// If all Faces have the same color of their own, it is that of the Body: what
/// opens it next then has that color too, and no color is left that nobody sees.
pub(super) fn settle_color(b: &mut crate::scene::Body) {
    let first = b.mesh.faces.first().and_then(|f| f.color);
    if first.is_none() || b.mesh.faces.iter().any(|f| f.color != first) {
        return;
    }
    let mut mesh = (*b.mesh).clone();
    mesh.set_face_colors(None);
    let mesh = Arc::new(mesh);
    crate::cache::recolored(&b.mesh, &mesh);
    b.mesh = mesh;
    b.color = first;
}

pub(super) fn set_color(scene: &mut Scene, c: &SetColor) -> Result<Outcome, CommandError> {
    let whole = |id: &EntityId| scene.body(*id).is_some() || scene.group(*id).is_some();
    let (bodies, faces): (Vec<EntityId>, Vec<EntityId>) = c.ids.iter().partition(|id| whole(id));
    if !bodies.is_empty() || faces.is_empty() {
        bodies_or_groups(scene, &bodies)?;
    }
    let mut left: HashSet<EntityId> = faces.iter().copied().collect();
    if left.len() < faces.len() {
        return Err(CommandError::Invalid("a face is listed twice".into()));
    }
    let bodies = scene.bodies_in(&bodies);
    let mut modified = Vec::new();
    for b in &mut scene.bodies {
        let all = bodies.contains(&b.id);
        if all {
            b.color = c.color;
        }
        let on_it = |f: &Face| left.contains(&f.id);
        let some = !left.is_empty() && b.mesh.faces.iter().any(on_it);
        if some || all && b.mesh.has_face_colors() {
            let mut mesh = (*b.mesh).clone();
            for f in &mut mesh.faces {
                if all {
                    f.color = None;
                }
                if left.remove(&f.id) {
                    f.color = c.color.filter(|c| Some(*c) != b.color);
                }
            }
            let mesh = Arc::new(mesh);
            crate::cache::recolored(&b.mesh, &mesh);
            b.mesh = mesh;
        }
        if some || all {
            modified.push(b.id);
        }
    }
    match faces.iter().find(|id| left.contains(id)) {
        Some(id) if scene.contains(*id) => Err(CommandError::Invalid(format!(
            "id {} is not a Body, a Group or a Face of a Body",
            id.0
        ))),
        Some(id) => Err(CommandError::NotFound(*id)),
        None => Ok(Outcome {
            modified,
            ..Default::default()
        }),
    }
}
