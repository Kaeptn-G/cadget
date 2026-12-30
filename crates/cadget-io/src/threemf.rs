//! 3MF export: a ZIP package with one XML model, as the 3MF core
//! specification describes it.

use std::collections::HashMap;
use std::io::{self, BufWriter, Seek, Write};

use cadget_core::{Body, Color, EntityId, Scene};

use crate::project::zip_err;
use crate::{IoError, refuse_non_manifold};

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

/// Above this the model may not fit into 4 GB, the limit of a plain ZIP entry.
const LARGE: usize = 10_000_000;

/// Stands for no color on a Body with colored Faces: about what is seen.
pub(crate) const PLAIN: Color = Color([0xCE, 0xD2, 0xD9]);

/// What a 3MF export wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Written {
    /// Top-level objects: Groups, and Bodies outside any Group.
    pub objects: usize,
    pub triangles: usize,
}

/// Writes all visible Bodies of the scene, in the order of the outliner. A
/// top-level Group becomes one object with a part for each Body in it, also
/// for those in Groups inside it: slicers know objects and their parts, but
/// no parts of parts. Any other Body becomes an object of its own. Every
/// vertex is where it is in the scene, so nothing needs a transform.
///
/// The colors of Bodies are base materials; slicers offer to match them to
/// filaments. A Body without a color refers to none. Where Faces have colors of
/// their own they are a color group instead, and each triangle names its color;
/// what has none is then written as [`PLAIN`], as every triangle needs one.
///
/// Refuses non-manifold Bodies like [`crate::scene_to_mesh`].
pub fn write_3mf(
    scene: &Scene,
    allow_non_manifold: bool,
    w: impl Write + Seek,
) -> Result<Written, IoError> {
    if !allow_non_manifold {
        refuse_non_manifold(scene)?;
    }
    let objects = objects(scene);
    let bodies = objects.iter().flat_map(|(_, bodies)| bodies);
    let size: usize = bodies.map(|b| b.cached().triangles().len()).sum();
    if size == 0 {
        return Err(IoError::Empty);
    }

    let mut zip = zip::ZipWriter::new(w);
    // Numbers as text pack well at any level; the lowest is much faster.
    let opts = zip::write::SimpleFileOptions::default().compression_level(Some(1));
    for (name, content) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", RELATIONSHIPS),
    ] {
        zip.start_file(name, opts).map_err(zip_err)?;
        zip.write_all(content.as_bytes())?;
    }
    zip.start_file("3D/3dmodel.model", opts.large_file(size > LARGE))
        .map_err(zip_err)?;
    let mut xml = BufWriter::with_capacity(1 << 16, &mut zip);
    let written = write_model(&objects, &mut xml)?;
    xml.flush()?;
    drop(xml);
    zip.finish().map_err(zip_err)?.flush()?;
    Ok(written)
}

/// The objects of the file: the name of the Group, if it is one, and the
/// visible Bodies in it.
fn objects(scene: &Scene) -> Vec<(Option<&str>, Vec<&Body>)> {
    let top = |id: EntityId| scene.parent(id).is_none();
    let groups = scene.groups.iter().filter(|g| top(g.id)).map(|g| {
        let bodies = scene.bodies_in(&[g.id]);
        let visible = bodies.into_iter().filter(|&id| scene.is_visible(id));
        let bodies = visible.filter_map(|id| scene.body(id)).collect();
        (Some(g.name.as_str()), bodies)
    });
    let bodies = scene.visible_bodies().filter(|b| top(b.id));
    let mut out: Vec<(_, Vec<&Body>)> = groups.chain(bodies.map(|b| (None, vec![b]))).collect();
    for (_, bodies) in &mut out {
        bodies.retain(|b| !b.cached().triangles().is_empty());
    }
    out.retain(|(_, bodies)| !bodies.is_empty());
    out
}

fn write_model(objects: &[(Option<&str>, Vec<&Body>)], w: &mut impl Write) -> io::Result<Written> {
    let bodies = || objects.iter().flat_map(|(_, bodies)| bodies);
    let by_face = bodies().any(|b| b.mesh.has_face_colors());
    let materials = match by_face {
        true => r#" xmlns:m="http://schemas.microsoft.com/3dmanufacturing/material/2015/02""#,
        false => "",
    };
    writeln!(w, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    writeln!(
        w,
        r#"<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"{materials}>"#
    )?;
    writeln!(w, r#"<metadata name="Application">Cadget</metadata>"#)?;
    writeln!(w, "<resources>")?;
    let mut written = Written::default();
    let mut last_id = 0;
    let mut items = Vec::new();
    let mut colors: Vec<Color> = (bodies())
        .flat_map(|b| match b.mesh.has_face_colors() {
            true => (b.colors().iter().map(|c| c.unwrap_or(PLAIN))).collect(),
            false => Vec::from_iter(b.color),
        })
        .collect();
    colors.sort_unstable();
    colors.dedup();
    if !colors.is_empty() {
        last_id += 1;
        let (tag, entry) = match by_face {
            true => ("m:colorgroup", "m:color color="),
            false => ("basematerials", "base displaycolor="),
        };
        writeln!(w, r#"<{tag} id="{last_id}">"#)?;
        for c in &colors {
            let name = if by_face {
                ""
            } else {
                &format!(r#" name="{c}""#)
            };
            writeln!(w, r#"<{entry}"{c}"{name}/>"#)?;
        }
        writeln!(w, "</{tag}>")?;
    }
    let palette = Palette {
        id: last_id,
        colors,
        by_face,
    };
    for (group, bodies) in objects {
        let first = last_id + 1;
        for body in bodies {
            last_id += 1;
            written.triangles += write_body(body, last_id, &palette, w)?;
        }
        if let Some(name) = group {
            let parts = first..=last_id;
            last_id += 1;
            write_object_tag(last_id, name, None, w)?;
            writeln!(w, "<components>")?;
            for part in parts {
                writeln!(w, r#"<component objectid="{part}"/>"#)?;
            }
            writeln!(w, "</components>\n</object>")?;
        }
        items.push(last_id);
    }
    writeln!(w, "</resources>\n<build>")?;
    for id in &items {
        writeln!(w, r#"<item objectid="{id}"/>"#)?;
    }
    writeln!(w, "</build>\n</model>")?;
    written.objects = items.len();
    Ok(written)
}

/// The colors of the file, as one resource.
struct Palette {
    id: usize,
    /// Sorted.
    colors: Vec<Color>,
    /// Whether triangles name their colors.
    by_face: bool,
}

impl Palette {
    fn index(&self, c: Color) -> usize {
        self.colors.binary_search(&c).expect("collected before")
    }
}

/// `color` is the id of the materials and which of them it is.
fn write_object_tag(
    id: usize,
    name: &str,
    color: Option<(usize, usize)>,
    w: &mut impl Write,
) -> io::Result<()> {
    let name = escape(name);
    write!(w, r#"<object id="{id}" type="model" name="{name}""#)?;
    if let Some((materials, index)) = color {
        write!(w, r#" pid="{materials}" pindex="{index}""#)?;
    }
    writeln!(w, ">")
}

/// Writes the Body as a mesh object and returns how many triangles it has.
///
/// Vertices keep the sharing they have in the Body. That is what makes it
/// Manifold: merging all that are in the same place would join parts of a
/// Body that only touch along an edge.
fn write_body(body: &Body, id: usize, palette: &Palette, w: &mut impl Write) -> io::Result<usize> {
    let own_faces = body.mesh.has_face_colors();
    let color = match own_faces {
        // Not the color of the Body if every Face has another: the file would name one too many.
        true => {
            let seen = body.colors();
            let own = seen.contains(&body.color).then_some(body.color);
            own.or(seen.first().copied()).map(|c| c.unwrap_or(PLAIN))
        }
        false => body.color,
    };
    let index = color.map(|c| palette.index(c));
    write_object_tag(id, &body.name, index.map(|i| (palette.id, i)), w)?;
    // The index of the color of each Face, if triangles name theirs.
    let mut of_face: HashMap<EntityId, usize> = HashMap::new();
    if let Some(i) = index.filter(|_| palette.by_face) {
        let faces = body.mesh.faces.iter();
        of_face.extend(faces.map(|f| (f.id, f.color.map_or(i, |c| palette.index(c)))));
    }
    writeln!(w, "<mesh>\n<vertices>")?;
    let cached = body.cached();
    // Not allowed in the file; only a Body that is not Manifold has them.
    let proper = |t: &[u32; 3]| t[0] != t[1] && t[1] != t[2] && t[2] != t[0];
    let triangles = || cached.triangles().iter().filter(|t| proper(&t.v));
    // The number of each vertex in the file; those no triangle uses are left out.
    let mut index = vec![u32::MAX; body.mesh.vertices.len()];
    let mut count = 0;
    for i in triangles().flat_map(|t| t.v) {
        let at = &mut index[i as usize];
        if *at == u32::MAX {
            *at = count;
            count += 1;
            let v = body.mesh.vertices[i as usize];
            // `{}` gives the shortest digits that mean the same number, never an exponent.
            writeln!(w, r#"<vertex x="{}" y="{}" z="{}"/>"#, v.x, v.y, v.z)?;
        }
    }
    writeln!(w, "</vertices>\n<triangles>")?;
    let mut n = 0;
    for t in triangles() {
        let [a, b, c] = t.v.map(|i| index[i as usize]);
        write!(w, r#"<triangle v1="{a}" v2="{b}" v3="{c}""#)?;
        if let Some(color) = of_face.get(&t.face) {
            write!(w, r#" pid="{}" p1="{color}""#, palette.id)?;
        }
        writeln!(w, "/>")?;
        n += 1;
    }
    writeln!(w, "</triangles>\n</mesh>\n</object>")?;
    Ok(n)
}

/// `s` as the value of an XML attribute. Characters XML cannot hold at all
/// become a replacement character.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // As they are, a reader would turn them into spaces.
            '\t' | '\n' | '\r' => out.push_str(&format!("&#{};", c as u32)),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TriangleMesh;
    use cadget_core::command::{
        DrawCircle, DrawRectangle, ImportKind, ImportMesh, MakeGroup, PushPull, Rename, SetColor,
        SetVisible,
    };
    use cadget_core::{Command, DVec3, Document};
    use std::io::{Cursor, Read};

    /// An object as read back: its mesh, or the ids of its components.
    #[derive(Debug, Default)]
    struct Object {
        id: usize,
        name: String,
        /// The color its `pid` and `pindex` lead to.
        color: Option<String>,
        /// Those the triangles name.
        triangle_colors: Vec<String>,
        mesh: TriangleMesh,
        components: Vec<usize>,
    }

    struct Package {
        xml: String,
        /// In the order of the file.
        objects: Vec<Object>,
        items: Vec<usize>,
    }

    impl Package {
        fn object(&self, id: usize) -> &Object {
            self.objects.iter().find(|o| o.id == id).unwrap()
        }

        /// The name of each item, and the names of its parts.
        fn names(&self) -> Vec<(&str, Vec<&str>)> {
            let items = self.items.iter().map(|&i| self.object(i));
            items
                .map(|o| {
                    let parts = o.components.iter().map(|&c| self.object(c).name.as_str());
                    (o.name.as_str(), parts.collect())
                })
                .collect()
        }
    }

    fn unescape(s: &str) -> String {
        [
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#10;", "\n"),
            ("&amp;", "&"),
        ]
        .iter()
        .fold(s.to_string(), |s, (from, to)| s.replace(from, to))
    }

    /// Reads a package back; knows only as much XML as the export writes.
    fn read(bytes: Vec<u8>) -> Package {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut part = |name: &str| {
            let mut s = String::new();
            zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        assert!(part("[Content_Types].xml").contains(r#"Extension="model""#));
        assert!(part("_rels/.rels").contains(r#"Target="/3D/3dmodel.model""#));
        let xml = part("3D/3dmodel.model");
        let (mut objects, mut items) = (Vec::<Object>::new(), Vec::new());
        let (mut materials, mut colors) = (0, Vec::<String>::new());
        for tag in xml.split('<').skip(1) {
            let tag = tag.trim_end().trim_end_matches('>').trim_end_matches('/');
            let (kind, rest) = tag.split_once(' ').unwrap_or((tag, ""));
            let mut fields = rest.split('"');
            let mut attr = HashMap::new();
            while let (Some(k), Some(v)) = (fields.next(), fields.next()) {
                attr.insert(k.trim().trim_end_matches('='), v);
            }
            let id = |k: &str| attr[k].parse::<usize>().unwrap();
            match kind {
                "basematerials" | "m:colorgroup" => materials = id("id"),
                "base" => colors.push(attr["displaycolor"].into()),
                "m:color" => colors.push(attr["color"].into()),
                "object" => objects.push(Object {
                    id: id("id"),
                    name: unescape(attr["name"]),
                    color: attr.contains_key("pid").then(|| {
                        assert_eq!(id("pid"), materials);
                        colors[id("pindex")].clone()
                    }),
                    ..Default::default()
                }),
                "vertex" => {
                    let v = ["x", "y", "z"].map(|k| attr[k].parse::<f64>().unwrap());
                    let mesh = &mut objects.last_mut().unwrap().mesh;
                    mesh.vertices.push(DVec3::from_array(v));
                }
                "triangle" => {
                    let t = ["v1", "v2", "v3"].map(|k| id(k) as u32);
                    let object = objects.last_mut().unwrap();
                    object.mesh.triangles.push(t);
                    if attr.contains_key("pid") {
                        assert_eq!(id("pid"), materials);
                        object.triangle_colors.push(colors[id("p1")].clone());
                    }
                }
                "component" => {
                    let part = id("objectid");
                    assert!(objects.iter().any(|o| o.id == part), "defined before use");
                    objects.last_mut().unwrap().components.push(part);
                }
                "item" => items.push(id("objectid")),
                _ => {}
            }
        }
        let mut ids: Vec<usize> = objects.iter().map(|o| o.id).collect();
        ids.dedup();
        assert!(!ids.contains(&materials), "unique ids");
        assert!(ids.is_sorted() && ids.len() == objects.len(), "unique ids");
        Package {
            xml,
            objects,
            items,
        }
    }

    fn export(scene: &Scene, force: bool) -> Result<(Written, Package), IoError> {
        let mut buf = Cursor::new(Vec::new());
        let written = write_3mf(scene, force, &mut buf)?;
        Ok((written, read(buf.into_inner())))
    }

    /// Every edge of the triangles is shared by exactly one other, the other way round.
    fn is_manifold(m: &TriangleMesh) -> bool {
        let mut edges = HashMap::new();
        for [a, b, c] in &m.triangles {
            for e in [(a, b), (b, c), (c, a)] {
                *edges.entry(e).or_insert(0) += 1;
            }
        }
        edges
            .iter()
            .all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1))
    }

    fn run(doc: &mut Document, cmd: Command) -> EntityId {
        let out = doc.execute(&cmd).unwrap();
        out.created.first().map_or(EntityId(0), |id| *id)
    }

    /// A box 10 x 10 x 5 at `x`, called `name`.
    fn add_box(doc: &mut Document, x: f64, name: &str) -> EntityId {
        let face = run(
            doc,
            Command::DrawRectangle(DrawRectangle {
                corner: [x, 0.0, 0.0],
                width: 10.0,
                depth: 10.0,
                ..Default::default()
            }),
        );
        let distance = 5.0;
        let id = run(doc, Command::PushPull(PushPull { face, distance }));
        let name = name.into();
        run(doc, Command::Rename(Rename { id, name }));
        id
    }

    fn group(doc: &mut Document, ids: Vec<EntityId>, name: &str) -> EntityId {
        let name = Some(name.into());
        run(doc, Command::Group(MakeGroup { ids, name }))
    }

    #[test]
    fn a_top_level_group_is_one_object_with_a_part_per_body() {
        let mut doc = Document::new();
        let alone = add_box(&mut doc, 0.0, "Alone");
        let ids = [20.0, 40.0, 60.0].map(|x| add_box(&mut doc, x, &format!("Part {x}")));
        let inner = group(&mut doc, vec![ids[1], ids[2]], "Inner");
        group(&mut doc, vec![ids[0], inner], "Outer");
        let (written, file) = export(doc.scene(), false).unwrap();
        assert_eq!(
            file.names(),
            [
                ("Outer", vec!["Part 20", "Part 40", "Part 60"]),
                ("Alone", vec![])
            ]
        );
        assert_eq!((written.objects, written.triangles), (2, 48));
        assert!(file.xml.contains(r#"unit="millimeter""#));
        // Everything is where it was.
        for (id, name) in [(alone, "Alone"), (ids[2], "Part 60")] {
            let o = file.objects.iter().find(|o| o.name == name).unwrap();
            let body = doc.scene().body(id).unwrap();
            assert_eq!(o.mesh.vertices.len(), 8);
            assert!(
                o.mesh
                    .vertices
                    .iter()
                    .all(|v| body.mesh.vertices.contains(v))
            );
            assert!((o.mesh.volume() - 500.0).abs() < 1e-9 && is_manifold(&o.mesh));
        }
    }

    #[test]
    fn colors_are_materials_of_the_objects() {
        let mut doc = Document::new();
        let ids = [0.0, 20.0, 40.0, 60.0].map(|x| add_box(&mut doc, x, &format!("{x}")));
        let (_, file) = export(doc.scene(), false).unwrap();
        assert!(!file.xml.contains("basematerials"), "no colors, as before");
        group(&mut doc, vec![ids[0], ids[1]], "Both");
        let (red, blue) = (Color([217, 43, 43]), Color([43, 111, 217]));
        for (id, color) in [(ids[0], red), (ids[1], blue), (ids[2], red)] {
            let (ids, color) = (vec![id], Some(color));
            run(&mut doc, Command::SetColor(SetColor { ids, color }));
        }
        let (_, file) = export(doc.scene(), false).unwrap();
        let color = |name: &str| {
            let o = file.objects.iter().find(|o| o.name == name).unwrap();
            o.color.as_deref()
        };
        assert_eq!(
            ["0", "20", "40", "60", "Both"].map(color),
            [
                Some("#D92B2B"),
                Some("#2B6FD9"),
                Some("#D92B2B"),
                None,
                None
            ]
        );
        assert_eq!(file.xml.matches("<base ").count(), 2, "each color once");
    }

    #[test]
    fn a_color_no_face_shows_is_not_in_the_file() {
        for of_body in [None, Some("#112233")] {
            let mut doc = Document::new();
            let id = add_box(&mut doc, 0.0, "Box");
            let mut paint = |ids: Vec<EntityId>, color: Option<&str>| {
                let color = color.map(|c| c.parse().unwrap());
                let set = Command::SetColor(SetColor { ids, color });
                doc.execute(&set).unwrap();
                doc.scene().body(id).unwrap().mesh.clone()
            };
            let mesh = paint(vec![id], of_body);
            let faces: Vec<EntityId> = mesh.faces.iter().map(|f| f.id).collect();
            paint(faces[..3].to_vec(), Some("#D92B2B"));
            paint(faces[3..].to_vec(), Some("#2B6FD9"));
            let (_, package) = export(doc.scene(), false).unwrap();
            assert_eq!(package.xml.matches("<m:color ").count(), 2, "{of_body:?}");
            let object = &package.objects[0];
            assert_eq!(object.triangle_colors.len(), 12);
        }
    }

    #[test]
    fn colors_of_faces_are_named_by_the_triangles() {
        let mut doc = Document::new();
        let ids = [0.0, 20.0, 40.0].map(|x| add_box(&mut doc, x, &format!("{x}")));
        let (red, blue) = (Color([217, 43, 43]), Color([43, 111, 217]));
        let faces = [0, 1].map(|i| doc.scene().body(ids[i]).unwrap().mesh.faces[0].id);
        for (id, color) in [(ids[1], blue), (faces[0], red), (faces[1], red)] {
            let (ids, color) = (vec![id], Some(color));
            run(&mut doc, Command::SetColor(SetColor { ids, color }));
        }
        let (_, file) = export(doc.scene(), false).unwrap();
        assert!(file.xml.contains("xmlns:m=") && !file.xml.contains("basematerials"));
        for (name, rest) in [("0", PLAIN), ("20", blue)] {
            let o = file.objects.iter().find(|o| o.name == name).unwrap();
            assert_eq!(o.color, Some(rest.to_string()));
            let count = |c: Color| {
                let c = c.to_string();
                o.triangle_colors.iter().filter(|x| **x == c).count()
            };
            assert_eq!((count(red), count(rest)), (2, 10), "{name}");
        }
        let plain = file.objects.iter().find(|o| o.name == "40").unwrap();
        assert!(plain.color.is_none() && plain.triangle_colors.is_empty());
    }

    #[test]
    fn hidden_bodies_and_groups_are_left_out() {
        let mut doc = Document::new();
        let ids = [0.0, 20.0, 40.0, 60.0].map(|x| add_box(&mut doc, x, &format!("{x}")));
        group(&mut doc, vec![ids[0], ids[1]], "Half");
        let all = group(&mut doc, vec![ids[2]], "None");
        let hide = |doc: &mut Document, ids: Vec<EntityId>| {
            let visible = false;
            run(doc, Command::SetVisible(SetVisible { ids, visible }));
        };
        hide(&mut doc, vec![ids[1], all]);
        let (_, file) = export(doc.scene(), false).unwrap();
        assert_eq!(file.names(), [("Half", vec!["0"]), ("60", vec![])]);
        assert_eq!(file.objects.len(), 3, "nothing unused is in the file");
        hide(&mut doc, vec![ids[0], ids[3]]);
        assert!(matches!(export(doc.scene(), true), Err(IoError::Empty)));
    }

    #[test]
    fn names_survive_whatever_is_in_them() {
        let mut doc = Document::new();
        let name = "<Lid> & \"Büchse\" 'größer' 📦\n2 &amp;";
        add_box(&mut doc, 0.0, name);
        let (_, file) = export(doc.scene(), false).unwrap();
        assert_eq!(file.names(), [(name, vec![])]);
        assert_eq!(escape("a\u{1}b\0\u{ffff}"), "a\u{fffd}b\u{fffd}\u{fffd}");
    }

    #[test]
    fn numbers_are_exact_and_have_no_exponent() {
        let mut doc = Document::new();
        let id = add_box(&mut doc, 0.0, "Box");
        let mut scene = doc.scene().clone();
        let body = scene.bodies.iter_mut().find(|b| b.id == id).unwrap();
        let mesh = std::sync::Arc::make_mut(&mut body.mesh);
        for v in &mut mesh.vertices {
            *v += DVec3::new(1e-17, 0.1 + 0.2, 1e-7);
        }
        let expected = mesh.vertices.clone();
        let (_, file) = export(&scene, false).unwrap();
        let got = &file.objects[0].mesh.vertices;
        assert!(expected.iter().all(|v| got.contains(v)));
        let vertices = file.xml.lines().filter(|l| l.starts_with("<vertex "));
        let numbers = vertices.flat_map(|l| l.split('"').skip(1).step_by(2));
        for n in numbers {
            assert!(!n.contains(['e', 'E']), "{n}");
        }
    }

    #[test]
    fn a_hole_and_split_faces_stay_manifold() {
        let mut doc = Document::new();
        let id = add_box(&mut doc, 0.0, "Box");
        // A round hole through, and a notch whose corners lie on edges of the box.
        let circle = Command::DrawCircle(DrawCircle {
            center: [5.0, 5.0, 5.0],
            radius: 2.0,
            ..Default::default()
        });
        let notch = Command::DrawRectangle(DrawRectangle {
            corner: [0.0, 0.0, 5.0],
            width: 3.0,
            depth: 2.0,
            ..Default::default()
        });
        for (draw, distance) in [(circle, -5.0), (notch, -1.5)] {
            let face = run(&mut doc, draw);
            run(&mut doc, Command::PushPull(PushPull { face, distance }));
        }
        let body = doc.scene().body(id).unwrap();
        assert!(body.cached().report().is_manifold());
        let (written, file) = export(doc.scene(), false).unwrap();
        let mesh = &file.objects[0].mesh;
        assert_eq!(written.triangles, mesh.triangles.len());
        assert!(is_manifold(mesh));
        assert!((mesh.volume() - body.cached().volume()).abs() < 1e-9);
        assert!(mesh.volume() < 500.0 - 9.0 - 60.0);
    }

    #[test]
    fn an_open_body_is_written_only_when_allowed() {
        let mut doc = Document::new();
        run(
            &mut doc,
            Command::ImportMesh(ImportMesh {
                name: Some("flap".into()),
                vertices: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                triangles: vec![[0, 1, 2]],
                keep_position: true,
                kind: ImportKind::Auto,
                separate: false,
                ..Default::default()
            }),
        );
        let refused = export(doc.scene(), false);
        assert!(matches!(refused, Err(IoError::NotManifold(..))));
        let (written, _) = export(doc.scene(), true).unwrap();
        assert_eq!(written.triangles, 1);
    }
}
