//! Reading 3MF files: the core specification with colors and parts in other
//! files, and what slicers add about parts, filaments and painting.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};
use std::str::FromStr;

use cadget_core::Color;
use cadget_core::command::ImportMesh;
use cadget_core::glam::{DAffine3, DVec3};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use zip::ZipArchive;

use crate::IoError;
use crate::import::{Import, Node, Role};
use crate::paint::main_filament;
use crate::project::zip_err;
use crate::threemf::PLAIN;

/// How many triangles a file may hold, also counting objects used repeatedly:
/// a small file can name billions.
const MAX_TRIANGLES: usize = 20_000_000;
/// The same for objects and components.
const MAX_OBJECTS: usize = 100_000;
/// How deep components may lie in each other. Also ends circles.
const MAX_DEPTH: usize = 32;
/// The most that is read of a file with settings, in bytes, and of a model
/// without coming to the next tag.
const MAX_TEXT: u64 = 64 << 20;

/// Reads a 3MF file. `name` is for what has no name in it.
///
/// Every object to print becomes a Body, or a Group if it has several parts.
/// Colors come from the brush of a slicer, else from the triangle, the object
/// or the filament, in this order.
pub fn read_3mf(r: impl Read + Seek, name: &str) -> Result<Import, IoError> {
    let mut package = Package {
        zip: ZipArchive::new(r).map_err(zip_err)?,
    };
    let main = package.main_model()?;
    let filaments = package.filaments()?;
    let infos = package.infos()?;
    let mut files: HashMap<String, ModelFile> = HashMap::new();
    let mut to_read = vec![main.clone()];
    let mut size = 0;
    while let Some(path) = to_read.pop() {
        if files.contains_key(&path) {
            continue;
        }
        let file = package.model(&path, &filaments, &mut size)?;
        to_read.extend(file.paths().map(key));
        files.insert(path, file);
    }
    let mut builder = Builder {
        // Slicers leave the first filament out, but only if others are named.
        first: usize::from(
            infos.values().any(Info::names_filament) || files.values().any(|f| f.painted),
        ),
        files: &files,
        main: &main,
        filaments,
        infos,
        objects: 0,
        triangles: 0,
        simplified: false,
        index: Vec::new(),
    };
    let mut roots = Vec::new();
    for item in &files[&main].items {
        roots.extend(builder.item(item)?);
    }
    if roots.is_empty() {
        return Err(format("the 3MF file has no objects to print"));
    }
    Ok(Import {
        name: name.into(),
        roots,
        simplified: builder.simplified,
    })
}

fn format(message: impl Into<String>) -> IoError {
    IoError::Format(message.into())
}

/// A path as the keys of [`ZipArchive`] and of the files read have it.
fn key(path: &str) -> String {
    path.trim_start_matches('/').to_string()
}

struct Package<R> {
    zip: ZipArchive<R>,
}

impl<R: Read + Seek> Package<R> {
    /// The name in the package that `path` means; case does not count.
    fn find(&self, path: &str) -> Option<String> {
        let mut names = self.zip.file_names().filter_map(Result::ok);
        (names.find(|n| key(n).eq_ignore_ascii_case(path))).map(Into::into)
    }

    /// The whole of a small file, if there is one.
    fn text(&mut self, path: &str) -> Result<Option<String>, IoError> {
        let Some(name) = self.find(path) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        let file = self.zip.by_name(&name).map_err(zip_err)?;
        file.take(MAX_TEXT).read_to_end(&mut bytes)?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn main_model(&mut self) -> Result<String, IoError> {
        let mut main = None;
        if let Some(text) = self.text("_rels/.rels")? {
            each_tag(text.as_bytes(), |tag| {
                if let Tag::Open(b"Relationship", e) = tag
                    && attr::<String>(e, "Type")?.is_some_and(|t| t.ends_with("/3dmodel"))
                {
                    main = attr::<String>(e, "Target")?;
                }
                Ok(())
            })?;
        }
        let main = key(main.as_deref().unwrap_or("3D/3dmodel.model"));
        match self.find(&main) {
            Some(_) => Ok(main),
            None => Err(format("not a 3MF file: it holds no model")),
        }
    }

    /// The colors of the filaments, the first one first.
    fn filaments(&mut self) -> Result<Vec<Option<Color>>, IoError> {
        if let Some(text) = self.text("Metadata/project_settings.config")? {
            // A file with settings that make no sense still has its shapes.
            let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            let list = json["filament_colour"].as_array();
            let colors = list.into_iter().flatten();
            return Ok(colors.map(|c| c.as_str().and_then(color)).collect());
        }
        let text = self.text("Metadata/Slic3r_PE.config")?.unwrap_or_default();
        let list = |name: &str| -> Vec<Option<Color>> {
            let line = text.lines().find_map(|l| {
                let (k, v) = l.trim_start_matches([';', ' ']).split_once('=')?;
                (k.trim() == name).then_some(v)
            });
            let colors = line.into_iter().flat_map(|l| l.split(';'));
            colors.map(|c| color(c.trim().trim_matches('"'))).collect()
        };
        // The color of an extruder counts before that of its filament.
        let (own, filament) = (list("extruder_colour"), list("filament_colour"));
        let at = |list: &[Option<Color>], i| list.get(i).copied().flatten();
        Ok((0..own.len().max(filament.len()))
            .map(|i| at(&own, i).or(at(&filament, i)))
            .collect())
    }

    /// What the slicer says about the objects of the main model.
    fn infos(&mut self) -> Result<HashMap<u32, Info>, IoError> {
        for path in [
            "Metadata/model_settings.config",
            "Metadata/Slic3r_PE_model.config",
        ] {
            if let Some(text) = self.text(path)? {
                return read_infos(&text);
            }
        }
        Ok(HashMap::new())
    }

    fn model(
        &mut self,
        path: &str,
        filaments: &[Option<Color>],
        size: &mut usize,
    ) -> Result<ModelFile, IoError> {
        let name = (self.find(path))
            .ok_or_else(|| format(format!("the 3MF file lacks its part '{path}'")))?;
        let file = self.zip.by_name(&name).map_err(zip_err)?;
        let mut parser = ModelParser {
            filaments,
            size,
            out: ModelFile {
                unit: 1.0,
                objects: HashMap::new(),
                items: Vec::new(),
                painted: false,
            },
            by_cadget: false,
            in_application: false,
            palettes: HashMap::new(),
            palette: None,
            layers: Vec::new(),
            object: None,
        };
        each_tag(file, |tag| parser.tag(tag))?;
        Ok(parser.out)
    }
}

/// What [`each_tag`] finds. Names are without their namespace.
enum Tag<'a> {
    Open(&'a [u8], &'a BytesStart<'a>),
    Close(&'a [u8]),
    Text(&'a [u8]),
}

/// Stops a file that packs endless text into a few bytes: it would all have to
/// be kept until the next tag.
struct Limited<'a, R> {
    inner: R,
    /// How many bytes may still be read before the next tag.
    left: &'a Cell<u64>,
}

impl<R: Read> Read for Limited<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        let left = self.left.get().checked_sub(n as u64);
        self.left.set(
            left.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::FileTooLarge, TOO_LARGE))?,
        );
        Ok(n)
    }
}

fn each_tag(r: impl Read, mut f: impl FnMut(Tag) -> Result<(), IoError>) -> Result<(), IoError> {
    let left = Cell::new(MAX_TEXT);
    let limited = Limited {
        inner: r,
        left: &left,
    };
    let mut xml = Reader::from_reader(BufReader::with_capacity(1 << 16, limited));
    let mut buf = Vec::new();
    loop {
        buf.clear();
        left.set(MAX_TEXT);
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => f(Tag::Open(e.local_name().as_ref(), &e))?,
            Ok(Event::Empty(e)) => {
                f(Tag::Open(e.local_name().as_ref(), &e))?;
                f(Tag::Close(e.local_name().as_ref()))?;
            }
            Ok(Event::End(e)) => f(Tag::Close(e.local_name().as_ref()))?,
            Ok(Event::Text(e)) => f(Tag::Text(&e))?,
            Ok(Event::Eof) => return Ok(()),
            Ok(_) => {}
            Err(quick_xml::Error::Io(e)) if e.kind() == std::io::ErrorKind::FileTooLarge => {
                return Err(too_large());
            }
            Err(quick_xml::Error::Io(e)) => {
                return Err(IoError::Io(std::io::Error::new(e.kind(), e.to_string())));
            }
            Err(e) => return Err(format(e.to_string())),
        }
    }
}

/// Calls `f` with the name of each attribute, without its namespace, and its
/// value as it is in the file.
fn each_attr(
    e: &BytesStart,
    mut f: impl FnMut(&[u8], &str) -> Result<(), IoError>,
) -> Result<(), IoError> {
    for a in e.attributes().with_checks(false) {
        let a = a.map_err(|e| format(e.to_string()))?;
        let value = std::str::from_utf8(&a.value).map_err(|e| format(e.to_string()))?;
        f(a.key.local_name().as_ref(), value)?;
    }
    Ok(())
}

/// The value of one attribute, if it is there.
fn attr<T: FromStr>(e: &BytesStart, name: &str) -> Result<Option<T>, IoError> {
    for a in e.attributes().with_checks(false) {
        let a = a.map_err(|e| format(e.to_string()))?;
        if a.key.local_name().as_ref() == name.as_bytes() {
            let value = a.normalized_value(XmlVersion::Implicit1_0);
            let value = value.map_err(|e| format(e.to_string()))?;
            return parse(&value).map(Some);
        }
    }
    Ok(None)
}

fn needed<T: FromStr>(e: &BytesStart, name: &str) -> Result<T, IoError> {
    attr(e, name)?.ok_or_else(|| format(format!("the 3MF file lacks a value for '{name}'")))
}

fn parse<T: FromStr>(value: &str) -> Result<T, IoError> {
    let wrong = |_| format(format!("the 3MF file has a wrong value '{value}'"));
    value
        .parse()
        .or_else(|_| value.trim().parse())
        .map_err(wrong)
}

fn number(value: &str) -> Result<f64, IoError> {
    match parse::<f64>(value)? {
        n if n.is_finite() => Ok(n),
        _ => Err(format(format!("the 3MF file has a wrong value '{value}'"))),
    }
}

/// `#RRGGBB` or `#RRGGBBAA`; none if it cannot be seen at all.
fn color(value: &str) -> Option<Color> {
    let value = value.trim();
    match value.get(7..) {
        Some("") => value.parse().ok(),
        Some(alpha) if alpha.len() == 2 && alpha != "00" => value[..7].parse().ok(),
        _ => None,
    }
}

/// The `transform` of an item or component, with lengths in `unit` mm.
fn transform(e: &BytesStart, unit: f64) -> Result<DAffine3, IoError> {
    let Some(text) = attr::<String>(e, "transform")? else {
        return Ok(DAffine3::IDENTITY);
    };
    let list = text.split_whitespace().map(number);
    let list = list.collect::<Result<Vec<f64>, _>>()?;
    let m: [f64; 12] = (list.try_into())
        .map_err(|_| format(format!("the 3MF file has a wrong value '{text}'")))?;
    let mut m = DAffine3::from_cols_array(&m);
    m.translation *= unit;
    Ok(m)
}

/// One `.model` file.
struct ModelFile {
    /// Its unit in mm.
    unit: f64,
    objects: HashMap<u32, Object>,
    /// What is to be printed.
    items: Vec<Use>,
    /// Whether a brush gave some triangle a filament.
    painted: bool,
}

impl ModelFile {
    /// The other files it refers to.
    fn paths(&self) -> impl Iterator<Item = &str> {
        let parts = self.objects.values().flat_map(|o| &o.components);
        parts.chain(&self.items).filter_map(|u| u.path.as_deref())
    }
}

/// An object put somewhere: an item or a component.
struct Use {
    /// The file it is in, if not this one.
    path: Option<String>,
    object: u32,
    transform: DAffine3,
}

#[derive(Default)]
struct Object {
    name: Option<String>,
    /// Meant to support others, or something else that is not the model.
    aside: bool,
    /// The resource with its color, and of its triangles that name none.
    palette: Option<u32>,
    color: Option<Color>,
    /// In the unit of the file.
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    /// Those of single triangles; empty, or one for each.
    colors: Vec<Option<Color>>,
    /// Whether some triangle is painted in several colors.
    mixed: bool,
    components: Vec<Use>,
}

/// Which colors of a composite count, for each of its layers.
enum Layers {
    /// A mix of materials: the resource, and which of its colors.
    Composite(u32, Vec<usize>),
    /// Several resources on top of each other.
    Multi(Vec<u32>),
}

struct ModelParser<'a> {
    filaments: &'a [Option<Color>],
    /// Tags so far, in all files.
    size: &'a mut usize,
    out: ModelFile,
    /// Whether Cadget wrote the file.
    by_cadget: bool,
    in_application: bool,
    /// The colors of each resource.
    palettes: HashMap<u32, Vec<Option<Color>>>,
    /// The one being read.
    palette: Option<u32>,
    layers: Vec<Layers>,
    object: Option<(u32, Object)>,
}

impl ModelParser<'_> {
    fn tag(&mut self, tag: Tag) -> Result<(), IoError> {
        match tag {
            Tag::Open(name, e) => self.open(name, e),
            Tag::Text(text) => {
                if self.in_application && text.trim_ascii() == b"Cadget" {
                    self.by_cadget = true;
                }
                Ok(())
            }
            Tag::Close(name) => {
                match name {
                    b"metadata" => self.in_application = false,
                    b"object" => self.out.objects.extend(self.object.take()),
                    b"basematerials"
                    | b"colorgroup"
                    | b"compositematerials"
                    | b"multiproperties"
                    | b"texture2dgroup" => {
                        self.palette = None;
                        self.layers.clear();
                    }
                    _ => {}
                }
                Ok(())
            }
        }
    }

    fn open(&mut self, name: &[u8], e: &BytesStart) -> Result<(), IoError> {
        *self.size += 1;
        // A closed mesh has half as many vertices as triangles.
        if *self.size > 2 * MAX_TRIANGLES {
            return Err(too_large());
        }
        match name {
            b"vertex" => self.vertex(e),
            b"triangle" => self.triangle(e),
            b"model" => {
                let unit = attr::<String>(e, "unit")?;
                self.out.unit = match unit.as_deref() {
                    None | Some("millimeter") => 1.0,
                    Some("micron") => 0.001,
                    Some("centimeter") => 10.0,
                    Some("inch") => 25.4,
                    Some("foot") => 304.8,
                    Some("meter") => 1000.0,
                    Some(unit) => {
                        return Err(format(format!("the 3MF file has a wrong value '{unit}'")));
                    }
                };
                Ok(())
            }
            b"metadata" => {
                self.in_application =
                    attr::<String>(e, "name")?.is_some_and(|n| n == "Application");
                Ok(())
            }
            b"basematerials" | b"colorgroup" | b"texture2dgroup" => self.start_palette(e),
            b"compositematerials" => {
                self.start_palette(e)?;
                let of = needed(e, "matid")?;
                let which = list(&needed::<String>(e, "matindices")?)?;
                self.layers.push(Layers::Composite(of, which));
                Ok(())
            }
            b"multiproperties" => {
                self.start_palette(e)?;
                let pids = list(&needed::<String>(e, "pids")?)?;
                self.layers.push(Layers::Multi(pids));
                Ok(())
            }
            b"base" => self.add_color(attr::<String>(e, "displaycolor")?.and_then(|c| color(&c))),
            b"color" => {
                let c = attr::<String>(e, "color")?.and_then(|c| color(&c));
                // What Cadget writes for no color.
                self.add_color(c.filter(|c| !(self.by_cadget && *c == PLAIN)))
            }
            // Pictures are not read.
            b"tex2coord" => self.add_color(None),
            b"composite" => {
                let values: Vec<f64> = list(&needed::<String>(e, "values")?)?;
                let Some(Layers::Composite(of, which)) = self.layers.last() else {
                    return Ok(());
                };
                let most = (values.iter().zip(which)).reduce(|a, b| if b.0 > a.0 { b } else { a });
                let c = most.and_then(|(_, i)| self.color_of(*of, *i));
                self.add_color(c)
            }
            b"multi" => {
                let which: Vec<usize> = list(&needed::<String>(e, "pindices")?)?;
                let Some(Layers::Multi(pids)) = self.layers.last() else {
                    return Ok(());
                };
                // The last one is on top; what is left out is the first of its resource.
                let on_top = pids.iter().enumerate().rev();
                let c = on_top
                    .filter_map(|(k, pid)| self.color_of(*pid, which.get(k).copied().unwrap_or(0)))
                    .next();
                self.add_color(c)
            }
            b"object" => {
                let kind = attr::<String>(e, "type")?;
                let kind = kind.as_deref();
                let palette = attr(e, "pid")?;
                let index = attr(e, "pindex")?.unwrap_or(0);
                let color = palette.and_then(|pid| self.color_of(pid, index));
                let object = Object {
                    name: attr::<String>(e, "name")?.filter(|n| !n.trim().is_empty()),
                    aside: matches!(kind, Some("support" | "solidsupport" | "other")),
                    palette,
                    color,
                    ..Default::default()
                };
                self.object = Some((needed(e, "id")?, object));
                Ok(())
            }
            b"component" => {
                let part = self.used(e)?;
                if let Some((_, object)) = &mut self.object {
                    object.components.push(part);
                }
                Ok(())
            }
            b"item" => {
                let item = self.used(e)?;
                self.out.items.push(item);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn used(&self, e: &BytesStart) -> Result<Use, IoError> {
        Ok(Use {
            path: attr(e, "path")?,
            object: needed(e, "objectid")?,
            transform: transform(e, self.out.unit)?,
        })
    }

    fn start_palette(&mut self, e: &BytesStart) -> Result<(), IoError> {
        let id = needed(e, "id")?;
        self.palettes.insert(id, Vec::new());
        self.palette = Some(id);
        Ok(())
    }

    fn add_color(&mut self, c: Option<Color>) -> Result<(), IoError> {
        if let Some(palette) = self.palette.and_then(|id| self.palettes.get_mut(&id)) {
            palette.push(c);
        }
        Ok(())
    }

    fn color_of(&self, palette: u32, index: usize) -> Option<Color> {
        *self.palettes.get(&palette)?.get(index)?
    }

    fn vertex(&mut self, e: &BytesStart) -> Result<(), IoError> {
        let mut v = [None; 3];
        each_attr(e, |name, value| {
            let i = match name {
                b"x" => 0,
                b"y" => 1,
                b"z" => 2,
                _ => return Ok(()),
            };
            v[i] = Some(number(value)?);
            Ok(())
        })?;
        let [Some(x), Some(y), Some(z)] = v else {
            return Err(format("a vertex in the 3MF file lacks a coordinate"));
        };
        if let Some((_, object)) = &mut self.object {
            object.vertices.push([x, y, z]);
        }
        Ok(())
    }

    fn triangle(&mut self, e: &BytesStart) -> Result<(), IoError> {
        let mut v = [None; 3];
        let (mut pid, mut p1, mut paint) = (None, None, None);
        each_attr(e, |name, value| {
            match name {
                b"v1" => v[0] = Some(parse(value)?),
                b"v2" => v[1] = Some(parse(value)?),
                b"v3" => v[2] = Some(parse(value)?),
                b"pid" => pid = Some(parse::<u32>(value)?),
                b"p1" => p1 = Some(parse::<usize>(value)?),
                b"paint_color" | b"mmu_segmentation" => paint = main_filament(value.trim()),
                _ => {}
            }
            Ok(())
        })?;
        let [Some(a), Some(b), Some(c)] = v else {
            return Err(format("a triangle in the 3MF file lacks a corner"));
        };
        let painted = paint.and_then(|(n, _)| filament(self.filaments, n));
        let of_object = self.object.as_ref().and_then(|(_, o)| o.palette);
        let color = painted.or_else(|| self.color_of(pid.or(of_object)?, p1?));
        self.out.painted |= paint.is_some_and(|(n, _)| n > 0);
        let Some((_, object)) = &mut self.object else {
            return Ok(());
        };
        object.mixed |= paint.is_some_and(|(_, others)| others);
        if color.is_some() && object.colors.is_empty() {
            object.colors = vec![None; object.triangles.len()];
        }
        object.triangles.push([a, b, c]);
        if color.is_some() || !object.colors.is_empty() {
            object.colors.push(color);
        }
        Ok(())
    }
}

fn list<T: FromStr>(text: &str) -> Result<Vec<T>, IoError> {
    text.split_whitespace().map(parse).collect()
}

const TOO_LARGE: &str = "the 3MF file is too large";

fn too_large() -> IoError {
    format(TOO_LARGE)
}

/// The color of filament `n`, counted from 1.
fn filament(filaments: &[Option<Color>], n: usize) -> Option<Color> {
    *filaments.get(n.checked_sub(1)?)?
}

/// What a slicer says about an object.
#[derive(Default)]
struct Info {
    name: Option<String>,
    /// Counted from 1; 0 if it is not said.
    filament: usize,
    parts: Vec<PartInfo>,
}

impl Info {
    fn names_filament(&self) -> bool {
        self.filament > 0 || self.parts.iter().any(|p| p.filament > 0)
    }
}

struct PartInfo {
    which: Which,
    name: Option<String>,
    filament: usize,
    role: Role,
}

/// How a slicer says which part it means.
enum Which {
    /// The component with this object.
    Component(u32),
    /// The triangles from the first to the last one.
    Triangles(usize, usize),
}

fn read_infos(text: &str) -> Result<HashMap<u32, Info>, IoError> {
    let mut infos = HashMap::new();
    let mut object: Option<(u32, Info)> = None;
    let mut in_part = false;
    each_tag(text.as_bytes(), |tag| {
        match tag {
            Tag::Open(b"object", e) => object = Some((needed(e, "id")?, Info::default())),
            Tag::Close(b"object") => infos.extend(object.take()),
            Tag::Close(b"part" | b"volume") => in_part = false,
            Tag::Open(name @ (b"part" | b"volume"), e) => {
                let Some((_, info)) = &mut object else {
                    return Ok(());
                };
                let which = match name {
                    b"part" => Which::Component(needed(e, "id")?),
                    _ => Which::Triangles(needed(e, "firstid")?, needed(e, "lastid")?),
                };
                in_part = true;
                info.parts.push(PartInfo {
                    which,
                    name: None,
                    filament: 0,
                    role: role(&attr::<String>(e, "subtype")?.unwrap_or_default()),
                });
            }
            Tag::Open(b"metadata", e) => {
                let Some((_, info)) = &mut object else {
                    return Ok(());
                };
                let (Some(key), Some(value)) =
                    (attr::<String>(e, "key")?, attr::<String>(e, "value")?)
                else {
                    return Ok(());
                };
                let part = info.parts.last_mut().filter(|_| in_part);
                match (key.as_str(), part) {
                    ("name", part) if !value.trim().is_empty() => {
                        *part.map_or(&mut info.name, |p| &mut p.name) = Some(value);
                    }
                    ("extruder", part) => {
                        *part.map_or(&mut info.filament, |p| &mut p.filament) =
                            value.trim().parse().unwrap_or(0);
                    }
                    ("volume_type", Some(part)) => part.role = role(&value),
                    // Before there were types.
                    ("modifier", Some(part)) if value == "1" => part.role = Role::Aside,
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(infos)
}

fn role(kind: &str) -> Role {
    match kind {
        "negative_part" | "NegativeVolume" => Role::Negative,
        "modifier_part" | "support_enforcer" | "support_blocker" | "ParameterModifier"
        | "SupportEnforcer" | "SupportBlocker" => Role::Aside,
        _ => Role::Solid,
    }
}

/// Puts the objects together.
struct Builder<'a> {
    files: &'a HashMap<String, ModelFile>,
    main: &'a str,
    filaments: Vec<Option<Color>>,
    infos: HashMap<u32, Info>,
    /// The filament of what names none.
    first: usize,
    objects: usize,
    triangles: usize,
    simplified: bool,
    /// For [`Self::part`]: the new number of each vertex, `u32::MAX` for none.
    /// Kept, as a file can use a large object for many small parts.
    index: Vec<u32>,
}

/// What a part has from the object it is in.
#[derive(Clone, Copy)]
struct Within<'a> {
    file: &'a str,
    transform: DAffine3,
    filament: usize,
    role: Role,
    depth: usize,
}

impl<'a> Builder<'a> {
    fn item(&mut self, item: &'a Use) -> Result<Option<Node>, IoError> {
        let infos = std::mem::take(&mut self.infos);
        let info = infos.get(&item.object).filter(|_| item.path.is_none());
        let within = Within {
            file: self.main,
            transform: DAffine3::IDENTITY,
            filament: match info.map_or(0, |i| i.filament) {
                0 => self.first,
                n => n,
            },
            role: Role::Solid,
            depth: 0,
        };
        let node = self.object(item, within, info);
        self.infos = infos;
        node
    }

    fn object(
        &mut self,
        used: &'a Use,
        within: Within<'a>,
        info: Option<&Info>,
    ) -> Result<Option<Node>, IoError> {
        self.objects += 1;
        if self.objects > MAX_OBJECTS || within.depth > MAX_DEPTH {
            return Err(too_large());
        }
        let path = used.path.as_deref();
        let found = match path.map(|p| p.trim_start_matches('/')) {
            Some(path) => self.files.get_key_value(path),
            None => self.files.get_key_value(within.file),
        };
        let (file, model) = found.expect("every file referred to was read");
        let object = (model.objects.get(&used.object))
            .ok_or_else(|| format(format!("the 3MF file lacks its object {}", used.object)))?;
        let within = Within {
            file,
            transform: within.transform * used.transform,
            role: match object.aside {
                true => Role::Aside,
                false => within.role,
            },
            depth: within.depth + 1,
            ..within
        };
        let name = info.and_then(|i| i.name.clone());
        let name = name.or_else(|| object.name.clone());
        let mut children = Vec::new();
        for part in &object.components {
            let about = info.and_then(|i| {
                let is =
                    |p: &&PartInfo| matches!(p.which, Which::Component(id) if id == part.object);
                i.parts.iter().find(is)
            });
            let child = self.object(part, within.with(about), None)?;
            children.extend(child.map(|c| c.named(about.and_then(|p| p.name.clone()))));
        }
        if !object.triangles.is_empty() {
            self.simplified |= object.mixed;
            let split = info.and_then(|i| by_volume(object, &i.parts));
            match split {
                Some(split) => {
                    let parts = info.map_or(&[][..], |i| &i.parts);
                    for (k, triangles) in split.iter().enumerate() {
                        let about = parts.get(k);
                        let node = self.part(object, model.unit, triangles, within.with(about))?;
                        let name = about.and_then(|p| p.name.clone());
                        children.extend(node.map(|n| n.named(name)));
                    }
                }
                None => {
                    let all: Vec<usize> = (0..object.triangles.len()).collect();
                    let node = self.part(object, model.unit, &all, within)?;
                    if children.is_empty() {
                        return Ok(node.map(|n| n.named(name)));
                    }
                    children.extend(node);
                }
            }
        }
        Ok((!children.is_empty()).then_some(Node::Group { name, children }))
    }

    /// The part made of some triangles of `object`.
    fn part(
        &mut self,
        object: &Object,
        unit: f64,
        which: &[usize],
        within: Within,
    ) -> Result<Option<Node>, IoError> {
        if which.is_empty() {
            return Ok(None);
        }
        self.triangles += which.len();
        if self.triangles > MAX_TRIANGLES {
            return Err(too_large());
        }
        // A mirrored mesh would be inside out.
        let mirrored = within.transform.matrix3.determinant() < 0.0;
        if self.index.len() < object.vertices.len() {
            self.index.resize(object.vertices.len(), u32::MAX);
        }
        let mut vertices = Vec::new();
        let mut triangles = Vec::with_capacity(which.len());
        for &t in which {
            let mut out = [0; 3];
            for (to, &i) in out.iter_mut().zip(&object.triangles[t]) {
                let (Some(at), Some(v)) = (
                    self.index.get_mut(i as usize),
                    object.vertices.get(i as usize),
                ) else {
                    return Err(format("a triangle in the 3MF file lacks a corner"));
                };
                if *at == u32::MAX {
                    *at = vertices.len() as u32;
                    let v = DVec3::from_array(*v) * unit;
                    vertices.push(within.transform.transform_point3(v).to_array());
                }
                *to = *at;
            }
            if mirrored {
                out.swap(1, 2);
            }
            triangles.push(out);
        }
        for &i in which.iter().flat_map(|&t| &object.triangles[t]) {
            self.index[i as usize] = u32::MAX;
        }
        let color = object.color;
        let color = color.or_else(|| filament(&self.filaments, within.filament));
        let colors = match object.colors.is_empty() {
            true => Vec::new(),
            false => which.iter().map(|&t| object.colors[t]).collect(),
        };
        let (color, colors) = simplest(color, colors);
        let mesh = ImportMesh {
            vertices,
            triangles,
            color,
            colors,
            ..Default::default()
        };
        Ok(Some(Node::Part {
            name: None,
            mesh,
            role: within.role,
        }))
    }
}

impl Within<'_> {
    /// For a part of it that the slicer says this about.
    fn with(mut self, about: Option<&PartInfo>) -> Self {
        if let Some(p) = about {
            if p.filament > 0 {
                self.filament = p.filament;
            }
            if p.role != Role::Solid {
                self.role = p.role;
            }
        }
        self
    }
}

/// The triangles of each of `parts`, and last those of none. `None` if the
/// parts are not told by triangles, or not in a way that makes sense.
fn by_volume(object: &Object, parts: &[PartInfo]) -> Option<Vec<Vec<usize>>> {
    let mut left = vec![true; object.triangles.len()];
    let mut out = Vec::new();
    for p in parts {
        let Which::Triangles(first, last) = p.which else {
            return None;
        };
        let range = left.get_mut(first..last.checked_add(1)?)?;
        if range.iter().any(|free| !free) {
            return None;
        }
        range.fill(false);
        out.push((first..=last).collect());
    }
    if out.is_empty() {
        return None;
    }
    out.push((0..left.len()).filter(|&t| left[t]).collect());
    Some(out)
}

/// The same colors with none said twice: a triangle in the color of the Body
/// has none of its own, and one color for all is that of the Body.
fn simplest(
    body: Option<Color>,
    mut colors: Vec<Option<Color>>,
) -> (Option<Color>, Vec<Option<Color>>) {
    if let Some(&Some(first)) = colors.first()
        && colors.iter().all(|c| *c == Some(first))
    {
        return (Some(first), Vec::new());
    }
    for c in &mut colors {
        if *c == body {
            *c = None;
        }
    }
    if colors.iter().all(Option::is_none) {
        colors.clear();
    }
    (body, colors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write_3mf;
    use cadget_core::command::{DrawRectangle, MakeGroup, PushPull, Rename, SetColor};
    use cadget_core::{Body, Command, Document, EntityId, Scene};
    use std::io::{Cursor, Write};

    const RED: Color = Color([0xD9, 0x2B, 0x2B]);
    const BLUE: Color = Color([0x2B, 0x6F, 0xD9]);
    const MAIN: &str = "3D/3dmodel.model";

    fn package(files: &[(&str, &str)]) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(*name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap()
    }

    fn model(unit: &str, resources: &str, build: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="{unit}" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:m="m" xmlns:p="p">
<resources>{resources}</resources><build>{build}</build></model>"#
        )
    }

    /// The triangles of a cube, two for each side, the sides being
    /// bottom, top, front, right, back and left.
    const CUBE: [[usize; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];

    /// The inside of a mesh with a cube for each of `cubes`: its least corner
    /// and its size. `extra` gives further attributes of a triangle.
    fn mesh(cubes: &[([f64; 3], f64)], extra: impl Fn(usize) -> String) -> String {
        let (mut vertices, mut triangles) = (String::new(), String::new());
        for (k, ([x, y, z], size)) in cubes.iter().enumerate() {
            for (dx, dy, dz) in [
                (0, 0, 0),
                (1, 0, 0),
                (1, 1, 0),
                (0, 1, 0),
                (0, 0, 1),
                (1, 0, 1),
                (1, 1, 1),
                (0, 1, 1),
            ] {
                let at = |from: f64, d: i32| from + size * f64::from(d);
                let (x, y, z) = (at(*x, dx), at(*y, dy), at(*z, dz));
                vertices += &format!(r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
            }
            for (i, t) in CUBE.iter().enumerate() {
                let [a, b, c] = t.map(|v| v + 8 * k);
                let extra = extra(12 * k + i);
                triangles += &format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}" {extra}/>"#);
            }
        }
        format!("<mesh><vertices>{vertices}</vertices><triangles>{triangles}</triangles></mesh>")
    }

    fn cube(at: [f64; 3], size: f64) -> String {
        mesh(&[(at, size)], |_| String::new())
    }

    /// The Document with the package in it, where the file says.
    fn import(files: &[(&str, &str)]) -> (Document, crate::Added, Import) {
        let import = read_3mf(package(files), "file").unwrap();
        let mut doc = Document::new();
        let added = import.add(&mut doc, true).unwrap();
        (doc, added, import)
    }

    fn body<'a>(scene: &'a Scene, name: &str) -> &'a Body {
        let mut found = scene.bodies.iter().filter(|b| b.name == name);
        let body = found.next().unwrap_or_else(|| panic!("no body {name}"));
        assert!(found.next().is_none(), "several bodies {name}");
        body
    }

    fn bounds(b: &Body) -> ([f64; 3], [f64; 3]) {
        let all = b.mesh.vertices.iter();
        let (lo, hi) = all.fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
        (lo.to_array(), hi.to_array())
    }

    /// The Groups and Bodies as text: `name(child child)`.
    fn outline(scene: &Scene, ids: &[EntityId]) -> String {
        let one = |id: &EntityId| match scene.group(*id) {
            Some(g) => format!("{}({})", g.name, outline(scene, &g.children)),
            None => scene.body(*id).unwrap().name.clone(),
        };
        ids.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn what_cadget_writes_comes_back() {
        let mut doc = Document::new();
        let mut boxes = Vec::new();
        for (x, name) in [(0.0, "Alone"), (20.0, "A & \"B\""), (40.0, "Lid")] {
            let sketch = Command::DrawRectangle(DrawRectangle {
                corner: [x, 0.0, 0.0],
                width: 10.0,
                depth: 10.0,
                ..Default::default()
            });
            let face = doc.execute(&sketch).unwrap().created[0];
            let distance = 5.0;
            let pull = Command::PushPull(PushPull { face, distance });
            let id = doc.execute(&pull).unwrap().created[0];
            let name = name.into();
            doc.execute(&Command::Rename(Rename { id, name })).unwrap();
            boxes.push(id);
        }
        let group = Command::Group(MakeGroup {
            ids: boxes[1..].to_vec(),
            name: Some("Both".into()),
        });
        doc.execute(&group).unwrap();
        // One without a color but with a red Face, one blue, one plain.
        let face = doc.scene().body(boxes[0]).unwrap().mesh.faces[0].id;
        for (id, color) in [(face, RED), (boxes[1], BLUE)] {
            let (ids, color) = (vec![id], Some(color));
            doc.execute(&Command::SetColor(SetColor { ids, color }))
                .unwrap();
        }
        let mut file = Cursor::new(Vec::new());
        write_3mf(doc.scene(), false, &mut file).unwrap();

        let import = read_3mf(file, "file").unwrap();
        assert_eq!(import.part_count(), 1);
        let mut back = Document::new();
        let added = import.add(&mut back, true).unwrap();
        assert_eq!(
            outline(back.scene(), &added.top),
            "Both(A & \"B\" Lid) Alone"
        );
        for b in &doc.scene().bodies {
            let new = body(back.scene(), &b.name);
            assert_eq!(bounds(new), bounds(b));
            assert_eq!((new.color, new.kind), (b.color, b.kind), "{}", b.name);
            let faces = |b: &Body| b.mesh.faces.iter().filter(|f| f.color == Some(RED)).count();
            assert_eq!(faces(new), faces(b));
            assert_eq!(new.mesh.has_face_colors(), b.mesh.has_face_colors());
        }
        assert!(back.undo() && !back.can_undo(), "one undo step");
    }

    #[test]
    fn units_and_transforms_put_parts_in_their_place() {
        let resources = format!(
            r#"<object id="1" name="Part">{}</object>
<object id="2" name="Mirrored"><components><component objectid="1" transform="-1 0 0 0 1 0 0 0 1 0 0 0"/></components></object>
<object id="3" name="Turned"><components><component objectid="1" transform="0 1 0 -1 0 0 0 0 2 5 0 0"/></components></object>"#,
            cube([1.0, 0.0, 0.0], 1.0)
        );
        let build =
            r#"<item objectid="2"/><item objectid="3" transform = "1 0 0 0 1 0 0 0 1 0 0 1"/>"#;
        let (doc, added, _) = import(&[(MAIN, &model("centimeter", &resources, build))]);
        assert_eq!(outline(doc.scene(), &added.top), "Mirrored Turned");
        let mirrored = body(doc.scene(), "Mirrored");
        assert_eq!(bounds(mirrored), ([-20.0, 0.0, 0.0], [-10.0, 10.0, 10.0]));
        assert!(mirrored.cached().report().is_manifold() && mirrored.cached().volume() > 0.0);
        // x becomes y and y becomes -x, before it is moved.
        let turned = body(doc.scene(), "Turned");
        assert_eq!(bounds(turned), ([40.0, 10.0, 10.0], [50.0, 20.0, 30.0]));
    }

    #[test]
    fn all_of_a_file_is_placed_on_the_ground_together() {
        let resources = format!(
            r#"<object id="1" name="Low">{}</object><object id="2" name="High">{}</object>
<object id="3" name="Prop" type="support">{}</object>"#,
            cube([100.0, 100.0, 5.0], 10.0),
            cube([130.0, 100.0, 25.0], 10.0),
            cube([500.0, 0.0, 0.0], 10.0)
        );
        let build = r#"<item objectid="1"/><item objectid="2"/><item objectid="3"/>"#;
        let file = package(&[(MAIN, &model("millimeter", &resources, build))]);
        let mut doc = Document::new();
        let added = read_3mf(file, "file")
            .unwrap()
            .add(&mut doc, false)
            .unwrap();
        assert_eq!(bounds(body(doc.scene(), "Low")).0, [-20.0, -5.0, 0.0]);
        assert_eq!(bounds(body(doc.scene(), "High")).0, [10.0, -5.0, 20.0]);
        assert_eq!(added.aside, 1);
        assert!(body(doc.scene(), "Prop").hidden);
    }

    #[test]
    fn colors_come_from_all_kinds_of_resources() {
        let resources = |object: &str, extra: &dyn Fn(usize) -> String| {
            format!(
                r##"<basematerials id="1"><base name="a" displaycolor="#D92B2B"/><base name="b" displaycolor="#2B6FD9FF"/></basematerials>
<m:colorgroup id="2"><m:color color="#2B6FD9"/><m:color color="#11223300"/></m:colorgroup>
<m:compositematerials id="3" matid="1" matindices="0 1"><m:composite values="0.3 0.7"/></m:compositematerials>
<m:multiproperties id="4" pids="1 2"><m:multi pindices="0 1"/><m:multi pindices="0"/></m:multiproperties>
<object id="9" name="Cube" {object}>{}</object>"##,
                mesh(&[([0.0; 3], 10.0)], extra)
            )
        };
        let read = |object: &str, extra: &dyn Fn(usize) -> String| {
            let text = model(
                "millimeter",
                &resources(object, extra),
                r#"<item objectid="9"/>"#,
            );
            let (doc, ..) = import(&[(MAIN, &text)]);
            let body = body(doc.scene(), "Cube").clone();
            let own = body.mesh.faces.iter().filter_map(|f| f.color).collect();
            (body.color, own)
        };
        let none = |_: usize| String::new();
        let plain: Vec<Color> = Vec::new();
        for (object, color) in [
            ("", None),
            (r#"pid="1" pindex="0""#, Some(RED)),
            (r#"pid="1" pindex="1""#, Some(BLUE)),
            (r#"pid="2" pindex="1""#, None),
            (r#"pid="3" pindex="0""#, Some(BLUE)),
            (r#"pid="4" pindex="0""#, Some(RED)),
            (r#"pid="4" pindex="1""#, Some(BLUE)),
            (r#"pid="77" pindex="0""#, None),
        ] {
            assert_eq!(read(object, &none), (color, plain.clone()), "{object}");
        }
        // The top is blue, the rest as the object.
        let top = |t: usize| match t {
            2 | 3 => r#"pid="2" p1="0""#.to_string(),
            _ => String::new(),
        };
        assert_eq!(read(r#"pid="1" pindex="0""#, &top), (Some(RED), vec![BLUE]));
        assert_eq!(read(r#"pid="1" pindex="1""#, &top), (Some(BLUE), vec![]));
        // Without a resource of its own it means that of the object.
        let short = |t: usize| match t {
            2 | 3 => r#"p1="1""#.to_string(),
            _ => String::new(),
        };
        assert_eq!(
            read(r#"pid="1" pindex="0""#, &short),
            (Some(RED), vec![BLUE])
        );
        let all = |_: usize| r#"pid="1" p1="0""#.to_string();
        assert_eq!(read("", &all), (Some(RED), vec![]));
    }

    const FILAMENTS: &str = r##"{"filament_colour": ["#D92B2B", "#2B6FD9", "#00000000"]}"##;

    /// As Bambu Studio writes it: one object with a part for each of `parts`,
    /// which are the inside of an object and what the settings say of it.
    fn bambu(parts: &[(String, &str)]) -> (Document, crate::Added, Import) {
        let (mut objects, mut components, mut settings) =
            (String::new(), String::new(), String::new());
        for (i, (mesh, about)) in parts.iter().enumerate() {
            let id = i + 1;
            objects += &format!(r#"<object id="{id}" type="model">{mesh}</object>"#);
            components += &format!(r#"<component p:path="/3D/Objects/a.model" objectid="{id}"/>"#);
            settings += &format!(r#"<part id="{id}" {about}</part>"#);
        }
        let object = format!(r#"<object id="50"><components>{components}</components></object>"#);
        let main = model("millimeter", &object, r#"<item objectid="50"/>"#);
        let settings = format!(
            r#"<config><object id="50"><metadata key="name" value="Whole"/><metadata key="extruder" value="1"/>{settings}</object></config>"#
        );
        import(&[
            (MAIN, &main),
            ("3D/Objects/a.model", &model("millimeter", &objects, "")),
            ("Metadata/project_settings.config", FILAMENTS),
            ("Metadata/model_settings.config", &settings),
        ])
    }

    #[test]
    fn parts_of_bambu_studio_have_names_filaments_and_kinds() {
        let (doc, added, import) = bambu(&[
            (
                cube([0.0; 3], 10.0),
                r#"subtype="normal_part"><metadata key="name" value="First"/>"#,
            ),
            (
                cube([20.0, 0.0, 0.0], 10.0),
                r#"subtype="normal_part"><metadata key="name" value="Second"/><metadata key="extruder" value="2"/>"#,
            ),
            (
                cube([40.0, 0.0, 0.0], 10.0),
                r#"subtype="normal_part"><metadata key="name" value="Clear"/><metadata key="extruder" value="3"/>"#,
            ),
            (
                cube([5.0, 5.0, 5.0], 10.0),
                r#"subtype="negative_part"><metadata key="name" value="Hole"/>"#,
            ),
            (
                cube([0.0, 0.0, 50.0], 10.0),
                r#"subtype="modifier_part"><metadata key="name" value="Denser"/>"#,
            ),
        ]);
        let scene = doc.scene();
        assert_eq!(
            outline(scene, &added.top),
            "Whole(First Second Clear Denser)"
        );
        assert_eq!(
            ["First", "Second", "Clear"].map(|n| body(scene, n).color),
            [Some(RED), Some(BLUE), None]
        );
        assert_eq!(
            (added.subtracted, added.not_subtracted, added.aside),
            (1, 0, 1)
        );
        assert!((body(scene, "First").cached().volume() - 875.0).abs() < 1e-6);
        assert!((body(scene, "Second").cached().volume() - 1000.0).abs() < 1e-6);
        assert!(body(scene, "Denser").hidden && !body(scene, "First").hidden);
        assert!(!import.simplified);
    }

    #[test]
    fn a_negative_volume_that_cannot_be_subtracted_stays_hidden() {
        let far = r#"subtype="negative_part"><metadata key="name" value="Far"/>"#;
        let around = r#"subtype="negative_part"><metadata key="name" value="Around"/>"#;
        let normal = r#"subtype="normal_part"><metadata key="name" value="Part"/>"#;
        let (doc, added, _) = bambu(&[
            (cube([0.0; 3], 10.0), normal),
            (cube([90.0; 3], 10.0), far),
            // Nothing would be left.
            (cube([-5.0; 3], 20.0), around),
        ]);
        assert_eq!((added.subtracted, added.not_subtracted), (0, 2));
        let scene = doc.scene();
        assert_eq!(outline(scene, &added.top), "Whole(Part Far Around)");
        assert!(body(scene, "Far").hidden && body(scene, "Around").hidden);
        assert!((body(scene, "Part").cached().volume() - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn one_part_that_is_left_needs_no_group() {
        let (doc, added, _) = bambu(&[
            (
                cube([0.0; 3], 10.0),
                r#"subtype="normal_part"><metadata key="name" value="Inner"/>"#,
            ),
            (cube([5.0; 3], 10.0), r#"subtype="negative_part">"#),
        ]);
        assert_eq!(outline(doc.scene(), &added.top), "Whole");
        assert!(doc.scene().groups.is_empty());
    }

    #[test]
    fn painted_triangles_get_the_color_of_their_filament() {
        let paint = |codes: &'static [(usize, &str)]| {
            mesh(&[([0.0; 3], 10.0)], move |t| {
                let code = codes.iter().find(|(i, _)| *i == t);
                code.map_or(String::new(), |(_, c)| format!(r#"paint_color="{c}""#))
            })
        };
        let part = r#"subtype="normal_part">"#;
        let (doc, _, import) = bambu(&[(paint(&[(2, "8"), (3, "8")]), part)]);
        let whole = body(doc.scene(), "Whole");
        assert_eq!(whole.color, Some(RED));
        let own: Vec<Color> = whole.mesh.faces.iter().filter_map(|f| f.color).collect();
        assert_eq!((own, import.simplified), (vec![BLUE], false));
        // Three quarters in the second filament.
        let (doc, _, import) = bambu(&[(paint(&[(2, "88843"), (3, "8")]), part)]);
        assert!(body(doc.scene(), "Whole").mesh.has_face_colors());
        assert!(import.simplified);
    }

    #[test]
    fn volumes_of_prusaslicer_are_ranges_of_triangles() {
        let cubes = [
            ([0.0; 3], 10.0),
            ([20.0, 0.0, 0.0], 10.0),
            ([5.0, 5.0, 5.0], 10.0),
            ([0.0, 0.0, 50.0], 10.0),
        ];
        let object = format!(
            r#"<object id="1" type="model">{}</object>"#,
            mesh(&cubes, |_| String::new())
        );
        let main = model("millimeter", &object, r#"<item objectid="1"/>"#);
        let volume = |k: usize, name: &str, kind: &str| {
            let (first, last) = (12 * k, 12 * k + 11);
            format!(
                r#"<volume firstid="{first}" lastid="{last}"><metadata type="volume" key="name" value="{name}"/>{kind}</volume>"#
            )
        };
        let settings = |last: String| {
            format!(
                r#"<config><object id="1"><metadata type="object" key="name" value="Whole"/>{}{}{}{last}</object></config>"#,
                volume(0, "First", ""),
                volume(
                    1,
                    "Second",
                    r#"<metadata type="volume" key="extruder" value="2"/>"#
                ),
                volume(
                    2,
                    "Hole",
                    r#"<metadata type="volume" key="volume_type" value="NegativeVolume"/>"#
                ),
            )
        };
        let colors = "; extruder_colour = \"\";#2B6FD9\n; filament_colour = #D92B2B;#000000\n";
        let read = |last: String| {
            import(&[
                (MAIN, &main),
                ("Metadata/Slic3r_PE.config", colors),
                ("Metadata/Slic3r_PE_model.config", &settings(last)),
            ])
        };
        let old = r#"<metadata type="volume" key="modifier" value="1"/>"#;
        let (doc, added, _) = read(volume(3, "Denser", old));
        let scene = doc.scene();
        assert_eq!(outline(scene, &added.top), "Whole(First Second Denser)");
        assert_eq!(
            ["First", "Second"].map(|n| body(scene, n).color),
            [Some(RED), Some(BLUE)]
        );
        assert!((body(scene, "First").cached().volume() - 875.0).abs() < 1e-6);
        assert!(body(scene, "Denser").hidden);
        // Ranges that make no sense are not used: all of it is one Body.
        let (doc, added, import) = read(volume(7, "Beyond", ""));
        assert_eq!(outline(doc.scene(), &added.top), "Whole");
        assert_eq!(import.part_count(), 4);
    }

    #[test]
    fn paint_alone_says_that_the_rest_is_the_first_filament() {
        let top = |t: usize| match t {
            2 | 3 => r#"slic3rpe:mmu_segmentation="8""#.to_string(),
            _ => String::new(),
        };
        let object = mesh(&[([0.0; 3], 10.0)], top);
        let resources = format!(r#"<object id="1" name="Cube">{object}</object>"#);
        let main = model("millimeter", &resources, r#"<item objectid="1"/>"#);
        let colors = "; filament_colour = #D92B2B;#2B6FD9\n";
        let (doc, ..) = import(&[(MAIN, &main), ("Metadata/Slic3r_PE.config", colors)]);
        let cube = body(doc.scene(), "Cube");
        assert_eq!(cube.color, Some(RED));
        assert!(cube.mesh.faces.iter().any(|f| f.color == Some(BLUE)));
    }

    #[test]
    fn a_group_without_a_name_has_that_of_the_file() {
        let resources = format!(
            r#"<object id="1" name="A">{}</object><object id="2">{}</object>
<object id="3"><components><component objectid="1"/><component objectid="2"/></components></object>"#,
            cube([0.0; 3], 10.0),
            cube([20.0, 0.0, 0.0], 10.0)
        );
        let main = model("millimeter", &resources, r#"<item objectid="3"/>"#);
        let (doc, added, _) = import(&[(MAIN, &main)]);
        assert_eq!(outline(doc.scene(), &added.top), "file(A file)");
    }

    #[test]
    fn small_files_that_unpack_to_endless_ones_are_refused() {
        let endless = " ".repeat(MAX_TEXT as usize + (1 << 17));
        let file = package(&[(MAIN, &model("millimeter", &endless, ""))]);
        assert!(file.get_ref().len() < 1 << 20);
        let error = read_3mf(file, "file").unwrap_err().to_string();
        assert!(error.contains("too large"), "{error}");
        // Any tag counts, not only those of meshes.
        let mut size = 2 * MAX_TRIANGLES - 3;
        let text = model("millimeter", "<base/><base/>", "");
        let mut package = Package {
            zip: ZipArchive::new(package(&[(MAIN, &text)])).unwrap(),
        };
        let error = package.model(MAIN, &[], &mut size).err().unwrap();
        assert!(error.to_string().contains("too large"), "{error}");
    }

    #[test]
    fn many_small_uses_of_a_large_object_are_quick() {
        let vertices = r#"<vertex x="0" y="0" z="0"/>"#.repeat(100_000);
        let resources = format!(
            r#"<object id="1"><mesh><vertices>{vertices}</vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object>"#
        );
        let items = r#"<item objectid="1"/>"#.repeat(50_000);
        let file = package(&[(MAIN, &model("millimeter", &resources, &items))]);
        let start = std::time::Instant::now();
        assert_eq!(read_3mf(file, "file").unwrap().roots.len(), 50_000);
        // 20 GB would have to be filled otherwise.
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn a_mesh_with_several_parts_can_be_separated() {
        let two = mesh(&[([0.0; 3], 10.0), ([20.0, 0.0, 0.0], 10.0)], |_| {
            String::new()
        });
        let resources = format!(
            r#"<object id="1">{two}</object><object id="2" name="Cube">{}</object>"#,
            cube([50.0, 0.0, 0.0], 10.0)
        );
        let build = r#"<item objectid="1"/><item objectid="2"/>"#;
        let (doc, added, mut import) = import(&[(MAIN, &model("millimeter", &resources, build))]);
        assert_eq!(import.part_count(), 3);
        assert_eq!(outline(doc.scene(), &added.top), "file Cube");
        import.set_separate(true);
        let mut doc = Document::new();
        let added = import.add(&mut doc, true).unwrap();
        assert_eq!(outline(doc.scene(), &added.top), "file(file 1 file 2) Cube");
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let cube = cube([0.0; 3], 10.0);
        let object = format!(r#"<object id="1">{cube}</object>"#);
        let circle =
            r#"<object id="1"><components><component objectid="1"/></components></object>"#;
        // Each object holds the one before ten times.
        let mut many = object.clone();
        for id in 2..12 {
            let part = format!(r#"<component objectid="{}"/>"#, id - 1).repeat(10);
            many += &format!(r#"<object id="{id}"><components>{part}</components></object>"#);
        }
        let item = r#"<item objectid="1"/>"#;
        for (resources, build, reason) in [
            (object.as_str(), "", "no objects to print"),
            ("", item, "lacks its object 1"),
            (circle, item, "too large"),
            (&many, r#"<item objectid="11"/>"#, "too large"),
            (&object, r#"<item/>"#, "lacks a value for 'objectid'"),
            (&object, r#"<item objectid="x"/>"#, "wrong value 'x'"),
            (
                &object,
                r#"<item objectid="1" transform="1 0"/>"#,
                "wrong value '1 0'",
            ),
            (
                &object,
                r#"<item objectid="1" p:path="/3D/b.model"/>"#,
                "lacks its part '3D/b.model'",
            ),
            (
                &object.replacen("v1=\"0\"", "v1=\"99\"", 1),
                item,
                "lacks a corner",
            ),
            (
                &object.replacen("x=\"0\"", "x=\"NaN\"", 1),
                item,
                "wrong value 'NaN'",
            ),
        ] {
            let file = package(&[(MAIN, &model("millimeter", resources, build))]);
            let error = read_3mf(file, "file").unwrap_err().to_string();
            assert!(error.contains(reason), "{error} / {reason}");
        }
        let error = read_3mf(package(&[("a.txt", "")]), "file").unwrap_err();
        assert!(error.to_string().contains("it holds no model"), "{error}");
        assert!(read_3mf(Cursor::new(b"solid".to_vec()), "file").is_err());
    }
}
