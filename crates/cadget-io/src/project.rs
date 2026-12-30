//! The `.cadget` project format: a ZIP containing `meta.json` and `scene.json`.

use std::io::{Read, Seek, Write};

use cadget_core::Scene;
use serde::{Deserialize, Serialize};

use crate::IoError;

pub const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Meta {
    format: String,
    format_version: u32,
    units: String,
}

pub fn save_project(scene: &Scene, w: impl Write + Seek) -> Result<(), IoError> {
    let mut zip = zip::ZipWriter::new(w);
    let opts = zip::write::SimpleFileOptions::default();
    let meta = Meta {
        format: "cadget".into(),
        format_version: FORMAT_VERSION,
        units: "mm".into(),
    };
    zip.start_file("meta.json", opts).map_err(zip_err)?;
    serde_json::to_writer_pretty(&mut zip, &meta).map_err(json_err)?;
    zip.start_file("scene.json", opts).map_err(zip_err)?;
    serde_json::to_writer(&mut zip, scene).map_err(json_err)?;
    zip.finish().map_err(zip_err)?.flush()?;
    Ok(())
}

/// Reads a project and checks it: what comes back is safe to work with.
pub fn load_project(r: impl Read + Seek) -> Result<Scene, IoError> {
    let mut zip = zip::ZipArchive::new(r).map_err(zip_err)?;
    let meta: Meta =
        serde_json::from_reader(zip.by_name("meta.json").map_err(zip_err)?).map_err(json_err)?;
    if meta.format != "cadget" || meta.format_version > FORMAT_VERSION {
        return Err(IoError::Format(format!(
            "unsupported project: {} v{} (this build reads up to v{FORMAT_VERSION})",
            meta.format, meta.format_version
        )));
    }
    let mut scene: Scene =
        serde_json::from_reader(zip.by_name("scene.json").map_err(zip_err)?).map_err(json_err)?;
    scene.renumber_repeated_faces();
    scene.validate().map_err(IoError::Format)?;
    Ok(scene)
}

pub(crate) fn zip_err(e: zip::result::ZipError) -> IoError {
    match e {
        zip::result::ZipError::Io(e) => IoError::Io(e),
        e => IoError::Format(e.to_string()),
    }
}

fn json_err(e: serde_json::Error) -> IoError {
    IoError::Format(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{DrawRectangle, MakeGroup, PushPull};
    use cadget_core::{Command, Document};
    use serde_json::{Value, json};
    use std::io::Cursor;

    /// Two boxes, each in a Group of its own, as the JSON of `scene.json`.
    fn scene() -> Value {
        let mut doc = Document::new();
        for x in [0.0, 50.0] {
            let sketch = Command::DrawRectangle(DrawRectangle {
                corner: [x, 0.0, 0.0],
                width: 10.0,
                depth: 10.0,
                ..Default::default()
            });
            let face = doc.execute(&sketch).unwrap().created[0];
            let pull = Command::PushPull(PushPull {
                face,
                distance: 5.0,
            });
            let ids = doc.execute(&pull).unwrap().created;
            let group = Command::Group(MakeGroup { ids, name: None });
            doc.execute(&group).unwrap();
        }
        serde_json::to_value(doc.scene()).unwrap()
    }

    fn load(scene: &Value) -> Result<Scene, IoError> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("meta.json", opts).unwrap();
        zip.write_all(br#"{"format": "cadget", "format_version": 1, "units": "mm"}"#)
            .unwrap();
        zip.start_file("scene.json", opts).unwrap();
        zip.write_all(scene.to_string().as_bytes()).unwrap();
        load_project(zip.finish().unwrap())
    }

    #[test]
    fn broken_scenes_are_refused_with_a_reason() {
        load(&scene()).unwrap();
        let (g0, g1) = (
            scene()["groups"][0]["id"].clone(),
            scene()["groups"][1]["id"].clone(),
        );
        let face = "/bodies/0/mesh/faces/0";
        let cases = [
            (format!("{face}/outer/0"), json!(9999), "missing vertex"),
            (format!("{face}/outer"), json!([0, 1]), "three corners"),
            ("/bodies/0/mesh/faces".into(), json!([]), "no faces"),
            (
                "/bodies/0/id".into(),
                scene()["bodies"][1]["id"].clone(),
                "used twice",
            ),
            ("/next_id".into(), json!(3), "larger than next_id"),
            ("/next_id".into(), json!(u64::MAX), "too large"),
            ("/groups/0/children".into(), json!([9999]), "no body"),
            ("/groups/0/children".into(), json!([g1, g1]), "twice"),
            ("/groups/0/children".into(), json!([g0]), "contains itself"),
        ];
        for (at, value, reason) in cases {
            let mut broken = scene();
            *broken.pointer_mut(&at).unwrap() = value;
            let e = load(&broken).expect_err(&at).to_string();
            assert!(e.contains(reason), "{at}: {e}");
        }
        // Two Groups inside each other.
        let mut broken = scene();
        broken["groups"][0]["children"] = json!([g1]);
        broken["groups"][1]["children"] = json!([g0]);
        assert!(load(&broken).is_err());
    }

    #[test]
    fn colors_are_saved() {
        assert_eq!(scene()["bodies"][0].get("color"), None);
        let mut colored = scene();
        colored["bodies"][0]["color"] = json!("#D92B2B");
        let mut file = Cursor::new(Vec::new());
        save_project(&load(&colored).unwrap(), &mut file).unwrap();
        let loaded = load_project(file).unwrap();
        let colors: Vec<_> = loaded.bodies.iter().map(|b| b.color).collect();
        assert_eq!(colors, [Some(cadget_core::Color([217, 43, 43])), None]);
    }

    #[test]
    fn faces_that_share_an_id_get_new_ones() {
        let mut old = scene();
        old["bodies"][1]["mesh"]["faces"][2]["id"] =
            old["bodies"][0]["mesh"]["faces"][3]["id"].clone();
        let loaded = load(&old).unwrap();
        let (a, b) = (&loaded.bodies[0].mesh, &loaded.bodies[1].mesh);
        assert!(b.faces.iter().all(|f| a.face_index(f.id).is_none()));
    }
}
