//! What must hold in every scene. Commands keep it so; a file may not.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::DVec3;

use crate::scene::{Body, EntityId, Scene};

/// Ids above this are refused, so that new ones never run out.
const MAX_ID: u64 = u64::MAX / 2;

impl Scene {
    /// Checks what the rest of the program relies on: indices in range,
    /// finite numbers, unique ids and Groups that form a tree. `Err` says
    /// what is wrong. A Body need not be Manifold.
    pub fn validate(&self) -> Result<(), String> {
        self.check_ids()?;
        self.check_groups()?;
        for b in &self.bodies {
            check_mesh(b).map_err(|e| format!("body '{}': {e}", b.name))?;
        }
        for s in &self.sketch {
            let what = || format!("sketch face {}", s.id.0);
            if s.loops().any(|l| l.len() < 3) {
                return Err(format!("{} has fewer than three corners", what()));
            }
            finite(s.loops().flatten()).map_err(|e| format!("{}: {e}", what()))?;
            unit(s.normal).map_err(|e| format!("{}: {e}", what()))?;
        }
        for e in &self.edges {
            finite([&e.a, &e.b]).map_err(|m| format!("edge {}: {m}", e.id.0))?;
        }
        for g in &self.guides {
            finite([&g.point])
                .and_then(|()| g.direction.map_or(Ok(()), unit))
                .map_err(|e| format!("guide {}: {e}", g.id.0))?;
        }
        Ok(())
    }

    /// Gives Faces whose id another Face has too a new one. Up to version
    /// 0.1.5 a boolean that kept its tool left such Faces behind.
    pub fn renumber_repeated_faces(&mut self) {
        if self.last_id() > MAX_ID {
            return; // refused by `validate`
        }
        let mut seen = HashSet::new();
        for bi in 0..self.bodies.len() {
            let faces = &self.bodies[bi].mesh.faces;
            let repeated: Vec<usize> = (0..faces.len())
                .filter(|&fi| !seen.insert(faces[fi].id))
                .collect();
            for fi in repeated {
                let id = self.alloc_id();
                Arc::make_mut(&mut self.bodies[bi].mesh).faces[fi].id = id;
            }
        }
    }

    fn check_ids(&self) -> Result<(), String> {
        let faces = self.bodies.iter().flat_map(|b| &b.mesh.faces);
        let ids = (self.bodies.iter().map(|b| b.id))
            .chain(faces.map(|f| f.id))
            .chain(self.sketch.iter().map(|s| s.id))
            .chain(self.edges.iter().map(|e| e.id))
            .chain(self.guides.iter().map(|g| g.id))
            .chain(self.groups.iter().map(|g| g.id));
        let mut seen = HashSet::new();
        let last = self.last_id();
        if last > MAX_ID {
            return Err(format!("next_id {last} is too large"));
        }
        for id in ids {
            if id.0 > last {
                return Err(format!("id {} is larger than next_id {last}", id.0));
            }
            if !seen.insert(id) {
                return Err(format!("id {} is used twice", id.0));
            }
        }
        Ok(())
    }

    fn check_groups(&self) -> Result<(), String> {
        let members: HashSet<EntityId> = (self.bodies.iter().map(|b| b.id))
            .chain(self.groups.iter().map(|g| g.id))
            .collect();
        let mut parent: HashMap<EntityId, EntityId> = HashMap::new();
        for g in &self.groups {
            for c in &g.children {
                if !members.contains(c) {
                    return Err(format!(
                        "group '{}' contains {}, which is no body or group",
                        g.name, c.0
                    ));
                }
                if parent.insert(*c, g.id).is_some() {
                    return Err(format!("{} is in a group twice", c.0));
                }
            }
        }
        // Everything has one parent at most, so a walk up ends or goes round.
        let mut rooted = HashSet::new();
        for g in &self.groups {
            let mut path = HashSet::new();
            let mut at = Some(g.id);
            while let Some(id) = at.filter(|id| !rooted.contains(id)) {
                if !path.insert(id) {
                    return Err(format!("group '{}' contains itself", g.name));
                }
                at = parent.get(&id).copied();
            }
            rooted.extend(path);
        }
        Ok(())
    }
}

fn check_mesh(b: &Body) -> Result<(), String> {
    if b.mesh.faces.is_empty() {
        return Err("it has no faces".into());
    }
    finite(&b.mesh.vertices)?;
    let count = b.mesh.vertices.len();
    for f in &b.mesh.faces {
        if f.loops().any(|l| l.len() < 3) {
            return Err(format!("face {} has fewer than three corners", f.id.0));
        }
        if f.loops().flatten().any(|&i| i as usize >= count) {
            return Err(format!("face {} refers to a missing vertex", f.id.0));
        }
    }
    Ok(())
}

fn finite<'a>(points: impl IntoIterator<Item = &'a DVec3>) -> Result<(), String> {
    match points.into_iter().all(|p| p.is_finite()) {
        true => Ok(()),
        false => Err("a coordinate is not a finite number".into()),
    }
}

fn unit(v: DVec3) -> Result<(), String> {
    match (v.length() - 1.0).abs() < 1e-6 {
        true => Ok(()),
        false => Err("a direction does not have length 1".into()),
    }
}
