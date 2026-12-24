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
    serde_json::from_reader(zip.by_name("scene.json").map_err(zip_err)?).map_err(json_err)
}

fn zip_err(e: zip::result::ZipError) -> IoError {
    IoError::Format(e.to_string())
}

fn json_err(e: serde_json::Error) -> IoError {
    IoError::Format(e.to_string())
}
