//! File formats. STL is written by hand (binary and ASCII) and read via `stl_io`;
//! 3MF by hand as well, and read with `quick-xml`.

use std::io::{self, Read, Seek, Write};

use cadget_core::command::{ImportKind, ImportMesh};
use cadget_core::{DVec3, Scene};

mod file;
mod import;
mod paint;
mod project;
mod read3mf;
mod templates;
mod threemf;
pub use file::write_file;
pub use import::{Added, Import};
pub use project::{FORMAT_VERSION, load_project, save_project};
pub use read3mf::read_3mf;
pub use templates::{TemplateFile, TemplateFolder};
pub use threemf::{Written, write_3mf};

#[derive(Debug, thiserror::Error)]
pub enum IoError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("invalid file: {0}")]
    Format(String),
    #[error("scene has nothing to export")]
    Empty,
    #[error("body '{0}' is not manifold: {1}")]
    NotManifold(String, String),
}

/// A plain triangle soup in millimetres, as stored in STL files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriangleMesh {
    pub vertices: Vec<DVec3>,
    pub triangles: Vec<[u32; 3]>,
}

impl TriangleMesh {
    pub fn volume(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.vertices[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }
}

/// A visible Body that is not Manifold and may not print.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportProblem {
    pub body: String,
    pub issue: String,
}

/// What is wrong with the visible Bodies an export would write.
pub fn export_problems(scene: &Scene) -> Vec<ExportProblem> {
    scene
        .visible_bodies()
        .filter_map(|b| {
            Some(ExportProblem {
                body: b.name.clone(),
                issue: b.cached().report().describe()?,
            })
        })
        .collect()
}

fn refuse_non_manifold(scene: &Scene) -> Result<(), IoError> {
    match export_problems(scene).into_iter().next() {
        Some(p) => Err(IoError::NotManifold(p.body, p.issue)),
        None => Ok(()),
    }
}

/// Collects all visible Bodies of the scene into one triangle soup; hidden
/// ones are left out. Refuses non-manifold Bodies, because they would not
/// print, unless `allow_non_manifold` is set (after warning the user).
pub fn scene_to_mesh(scene: &Scene, allow_non_manifold: bool) -> Result<TriangleMesh, IoError> {
    if !allow_non_manifold {
        refuse_non_manifold(scene)?;
    }
    let mut out = TriangleMesh::default();
    for b in scene.visible_bodies() {
        let base = out.vertices.len() as u32;
        out.vertices.extend(&b.mesh.vertices);
        out.triangles
            .extend(b.cached().triangles().iter().map(|t| t.v.map(|i| i + base)));
    }
    if out.triangles.is_empty() {
        return Err(IoError::Empty);
    }
    Ok(out)
}

fn normal(m: &TriangleMesh, t: &[u32; 3]) -> DVec3 {
    let [a, b, c] = t.map(|i| m.vertices[i as usize]);
    (b - a).cross(c - a).normalize_or_zero()
}

pub fn write_stl_binary(m: &TriangleMesh, mut w: impl Write) -> io::Result<()> {
    let mut header = [0u8; 80];
    let tag = b"Cadget binary STL, units: mm";
    header[..tag.len()].copy_from_slice(tag);
    w.write_all(&header)?;
    w.write_all(&(m.triangles.len() as u32).to_le_bytes())?;
    for t in &m.triangles {
        let n = normal(m, t);
        for v in std::iter::once(n).chain(t.iter().map(|&i| m.vertices[i as usize])) {
            for c in [v.x, v.y, v.z] {
                w.write_all(&(c as f32).to_le_bytes())?;
            }
        }
        w.write_all(&[0, 0])?;
    }
    w.flush()
}

pub fn write_stl_ascii(m: &TriangleMesh, mut w: impl Write) -> io::Result<()> {
    writeln!(w, "solid cadget")?;
    for t in &m.triangles {
        let n = normal(m, t);
        writeln!(w, "  facet normal {:e} {:e} {:e}", n.x, n.y, n.z)?;
        writeln!(w, "    outer loop")?;
        for &i in t {
            let v = m.vertices[i as usize];
            writeln!(
                w,
                "      vertex {:e} {:e} {:e}",
                v.x as f32, v.y as f32, v.z as f32
            )?;
        }
        writeln!(w, "    endloop")?;
        writeln!(w, "  endfacet")?;
    }
    writeln!(w, "endsolid cadget")?;
    w.flush()
}

/// Reads an STL file as the `import_mesh` Command for a Body called `name`,
/// placed on the ground, Editable or Mesh as the mesh suggests.
pub fn import_stl(r: impl Read + Seek, name: &str) -> Result<ImportMesh, IoError> {
    let m = read_stl(r)?;
    if m.triangles.is_empty() {
        return Err(IoError::Format("the STL file has no triangles".into()));
    }
    Ok(ImportMesh {
        name: Some(name.to_string()),
        vertices: m.vertices.iter().map(|v| v.to_array()).collect(),
        triangles: m.triangles,
        keep_position: false,
        kind: ImportKind::Auto,
        separate: false,
        ..Default::default()
    })
}

/// Reads binary or ASCII STL. Identical vertices are shared.
pub fn read_stl(mut r: impl Read + Seek) -> Result<TriangleMesh, IoError> {
    let raw = stl_io::read_stl(&mut r)?;
    Ok(TriangleMesh {
        vertices: raw
            .vertices
            .iter()
            .map(|v| DVec3::new(v[0] as f64, v[1] as f64, v[2] as f64))
            .collect(),
        triangles: raw
            .faces
            .iter()
            .map(|f| f.vertices.map(|i| i as u32))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{DrawRectangle, PushPull};
    use cadget_core::{Command, Document};
    use std::io::Cursor;

    fn box_scene() -> Scene {
        let mut doc = Document::new();
        let s = doc
            .execute(&Command::DrawRectangle(DrawRectangle {
                corner: [0.0; 3],
                width: 20.0,
                depth: 10.0,
                ..Default::default()
            }))
            .unwrap()
            .created[0];
        doc.execute(&Command::PushPull(PushPull {
            face: s,
            distance: 5.01,
        }))
        .unwrap();
        doc.scene().clone()
    }

    #[test]
    fn binary_and_ascii_roundtrip_keep_volume_to_a_hundredth() {
        let m = scene_to_mesh(&box_scene(), false).unwrap();
        for ascii in [false, true] {
            let mut buf = Vec::new();
            if ascii {
                write_stl_ascii(&m, &mut buf).unwrap()
            } else {
                write_stl_binary(&m, &mut buf).unwrap()
            }
            let back = read_stl(Cursor::new(buf)).unwrap();
            assert_eq!(back.triangles.len(), 12);
            assert_eq!(back.vertices.len(), 8, "shared vertices are merged");
            assert!(
                (back.volume() - 20.0 * 10.0 * 5.01).abs() < 1e-3,
                "ascii={ascii} vol={}",
                back.volume()
            );
        }
    }

    #[test]
    fn project_roundtrip_is_lossless() {
        let scene = box_scene();
        let mut buf = Cursor::new(Vec::new());
        save_project(&scene, &mut buf).unwrap();
        buf.set_position(0);
        assert_eq!(load_project(buf).unwrap(), scene);
    }

    #[test]
    fn empty_scene_is_refused() {
        assert!(matches!(
            scene_to_mesh(&Scene::default(), false),
            Err(IoError::Empty)
        ));
    }

    #[test]
    fn hidden_bodies_are_not_exported() {
        use cadget_core::command::SetVisible;
        let mut doc = Document::from_scene(box_scene());
        let id = doc.scene().bodies[0].id;
        assert_eq!(
            scene_to_mesh(doc.scene(), false).unwrap().triangles.len(),
            12
        );
        doc.execute(&Command::SetVisible(SetVisible {
            ids: vec![id],
            visible: false,
        }))
        .unwrap();
        assert!(matches!(
            scene_to_mesh(doc.scene(), false),
            Err(IoError::Empty)
        ));
    }

    #[test]
    fn non_manifold_bodies_are_reported_and_exported_only_when_allowed() {
        use cadget_core::command::{ImportKind, ImportMesh};
        // A box without its top, as a Mesh Body.
        let m = scene_to_mesh(&box_scene(), false).unwrap();
        let without_top: Vec<[u32; 3]> = m
            .triangles
            .iter()
            .copied()
            .filter(|t| t.iter().any(|&i| m.vertices[i as usize].z < 1.0))
            .collect();
        let mut doc = Document::new();
        doc.execute(&Command::ImportMesh(ImportMesh {
            name: Some("tray".into()),
            vertices: m.vertices.iter().map(|v| v.to_array()).collect(),
            triangles: without_top,
            keep_position: true,
            kind: ImportKind::Auto,
            separate: false,
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(
            export_problems(doc.scene()),
            vec![ExportProblem {
                body: "tray".into(),
                issue: "4 open edges".into()
            }]
        );
        assert!(matches!(
            scene_to_mesh(doc.scene(), false),
            Err(IoError::NotManifold(..))
        ));
        assert_eq!(
            scene_to_mesh(doc.scene(), true).unwrap().triangles.len(),
            10
        );
    }

    #[test]
    fn an_stl_file_becomes_an_import_command() {
        let mut buf = Vec::new();
        write_stl_binary(&scene_to_mesh(&box_scene(), false).unwrap(), &mut buf).unwrap();
        let mesh = import_stl(Cursor::new(buf), "bracket").unwrap();
        let cmd = Command::ImportMesh(mesh);
        let mut doc = Document::new();
        let id = doc.execute(&cmd).unwrap().created[0];
        let b = doc.scene().body(id).unwrap();
        assert_eq!(b.name, "bracket");
        assert_eq!(b.mesh.faces.len(), 6);
        assert_eq!(b.mesh.bounds().0.to_array(), [-10.0, -5.0, 0.0]);
        assert_eq!(b.mesh.bounds().1.to_array(), [10.0, 5.0, 5.01]);
    }
}
