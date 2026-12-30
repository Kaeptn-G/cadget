//! Commands: the only way to change a Document (ADR 0003).
//!
//! Each Command has a params struct whose doc comments and JSON schema are
//! the single source for MCP tools, chat tools and script bindings.

use std::sync::Arc;

use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};

use crate::color::Color;
use crate::outline::Outline;
use crate::scene::{EntityId, Scene};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    DrawRectangle(DrawRectangle),
    DrawCircle(DrawCircle),
    DrawOutline(DrawOutline),
    DrawSphere(DrawSphere),
    Thread(Thread),
    DrawLine(DrawLine),
    PushPull(PushPull),
    Boolean(Boolean),
    Cut(Cut),
    Delete(Delete),
    Move(Move),
    Rotate(Rotate),
    Scale(Scale),
    ScaleFace(ScaleFace),
    RotateFace(RotateFace),
    ChamferEdges(ChamferEdges),
    RoundEdges(RoundEdges),
    PlaceOnPlane(PlaceOnPlane),
    AddGuide(AddGuide),
    Group(MakeGroup),
    Ungroup(Ungroup),
    SetGroup(SetGroup),
    Rename(Rename),
    SetVisible(SetVisible),
    SetColor(SetColor),
    ImportMesh(ImportMesh),
    ConvertBody(ConvertBody),
    Repair(Repair),
    Separate(Separate),
    PlaceTemplate(PlaceTemplate),
}

/// Draw a rectangle on the plane through `corner` with the given `normal` (default up, +Z).
/// Width runs along the plane's x axis, depth along its y axis; negative values extend
/// in the negative direction. Plane axes: x is `x_axis` if given, else world X on
/// horizontal planes and the horizontal direction Z × normal on all others; y = normal × x.
/// If the rectangle lies inside a Body Face with the same normal (from get_scene), it is
/// imprinted there and becomes a Face of that Body, so push_pull makes a pocket or boss;
/// otherwise it becomes a loose Sketch Face.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawRectangle {
    /// First corner [x, y, z] in mm.
    pub corner: [f64; 3],
    /// Extent along the plane's x axis in mm.
    pub width: f64,
    /// Extent along the plane's y axis in mm.
    pub depth: f64,
    /// Plane normal [x, y, z]; default [0, 0, 1]. Use a Face's normal to draw on that Face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Direction of the plane's x axis; default as described above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
}

/// Make a sphere around `center` as a new Editable Body of flat Faces: `segments` around the
/// equator (default: enough for the 0.01 mm chord tolerance, at most 128) and half as many
/// bands from pole to pole, with triangles at the poles and quads between. Every vertex lies
/// on the sphere and its poles lie exactly above and below the center, so it sits on the
/// ground with center [x, y, radius]. Like any Editable Body it can be drawn on, push/pulled
/// and used in booleans.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawSphere {
    /// Center [x, y, z] in mm.
    pub center: [f64; 3],
    /// Radius in mm.
    pub radius: f64,
    /// Segments around the equator, 4 to 512; default follows the chord tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<u32>,
}

/// Make a screw thread: a threaded rod as a new Editable Body, or with `hole_in` a threaded
/// hole in that Body. It is right-handed with the ISO metric profile (60°) and starts at
/// `center`, the middle of the rod or hole on a Face or the ground. A rod is exactly `diameter`
/// wide; a hole is wider by `clearance`, so that a printed rod and also a bought screw of the
/// same size turn in it. The thread rises from nothing over half a turn at each closed end, and
/// a hole has a small countersink where it starts. For a hole through the Body make `length` at
/// least as long as the Body is thick there: the thread is then open at both ends. Rods stay
/// separate Bodies; join one to a head with boolean (union). Below M6 a heat-set insert usually
/// holds better than a printed thread.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Thread {
    /// Middle of the thread where it starts [x, y, z] in mm.
    pub center: [f64; 3],
    /// Outer diameter of the screw in mm: 10 for M10.
    pub diameter: f64,
    /// Pitch in mm, how far one turn goes, at most 0.46 of the diameter; default the coarse
    /// pitch of the metric thread, which M3, M4, M5, M6, M8, M10, M12, M14, M16, M18 and M20
    /// have. Give it for every other diameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// Length of the rod along the normal (negative: against it), or depth of the hole against
    /// the normal, into the Body (the sign does not matter); at least two pitches.
    pub length: f64,
    /// Normal of the Face it starts on, pointing out of the Body; default [0, 0, 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Id of the Body to cut a threaded hole into; omit for a rod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole_in: Option<EntityId>,
    /// How much wider in diameter the hole is than the screw, in mm; default 0.3. Rods ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<f64>,
}

/// Draw a circle (as a polygon within the 0.01 mm chord tolerance) on the plane through
/// `center` with the given `normal` (default up, +Z). Like draw_rectangle, a circle inside
/// a Body Face with the same normal is imprinted into it (push_pull it inward for a hole),
/// otherwise it becomes a loose Sketch Face.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawCircle {
    /// Center [x, y, z] in mm.
    pub center: [f64; 3],
    /// Radius in mm.
    pub radius: f64,
    /// Plane normal [x, y, z]; default [0, 0, 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Number of segments; default follows the chord tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<u32>,
}

/// Draw one of the flat outlines that come with Cadget as templates: hexagon, slot, rounded
/// rectangle, teardrop, keyhole or D shape. Like draw_circle, one inside a Body Face with the
/// same normal is imprinted into it (push_pull it for a pocket or a peg), otherwise it becomes
/// a loose Sketch Face. The sizes are exact: for a part that has to fit in, add about 0.3 mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawOutline {
    /// The shape with its sizes in mm, such as {"shape": "hexagon", "across_flats": 10.3}.
    pub outline: Outline,
    /// Where its middle goes [x, y, z] in mm.
    pub center: [f64; 3],
    /// Plane normal [x, y, z]; default [0, 0, 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Direction of the outline's x axis; its y axis is normal × x. Default as for
    /// draw_rectangle, so on walls y points up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
}

/// Draw straight Edges through `points` (a polyline; repeat the first point to close it).
/// Edges that close a flat loop form a Sketch Face, a line across a Sketch Face splits it,
/// and a loop inside a Sketch Face cuts a hole into it (the inside becomes a Face of its
/// own). Edges that bound no Face stay loose Edges (listed under `edges` in get_scene).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawLine {
    /// At least two points [x, y, z] in mm; consecutive points must differ.
    pub points: Vec<[f64; 3]>,
}

/// Combine two or more Bodies. The result replaces `target` (keeping its id and name); `tool`
/// is removed unless `keep_tool` is true. Faces keep their ids where they survive.
/// Fails if the result would be empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Boolean {
    /// union, subtract (target minus tool) or intersect.
    pub op: crate::boolean::BooleanOp,
    /// Id of the Body that receives the result.
    pub target: EntityId,
    /// Id of the other Body.
    pub tool: EntityId,
    /// Ids of further Bodies to apply to the target in the same way, one after the other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<EntityId>,
    /// Keep the tool Bodies (default false).
    #[serde(default)]
    pub keep_tool: bool,
    /// keep (default) the colors of the Bodies, or give all of the result the color of the
    /// target or of the tool Body, also where Faces had one of their own.
    #[serde(default)]
    pub colors: crate::boolean::BooleanColors,
}

/// Cut Bodies in two along the plane through `point` with `normal`. The part behind the
/// plane (below it, for the default normal up) keeps the Body's id and name; the part on the
/// side the normal points to becomes a new Body in the same Group, listed under `created` in
/// the order of `modified`, followed by the pins, if any. Closed Bodies give closed parts: the cut gets Faces of its own. A
/// Body that is not manifold is cut too, but stays open there and becomes a Mesh Body. Bodies
/// the plane does not pass through stay as they are; fails if it passes through none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cut {
    /// Ids of Bodies or Groups; default all visible Bodies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<EntityId>,
    /// A point [x, y, z] in mm on the plane.
    pub point: [f64; 3],
    /// The plane's normal [x, y, z]; default [0, 0, 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Loose pins to join the parts with after printing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<Pins>,
}

/// Loose pins of a Cut: each gets a hole in both parts and becomes a Body of its own, lying
/// on the ground beside the model, ready to print. Fails if a pin does not lie on cut
/// material or leaves less than 0.4 mm of wall around its hole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pins {
    /// Where the pins cross the plane, each [x, y, z] in mm (moved onto the plane).
    pub at: Vec<[f64; 3]>,
    /// Pin diameter in mm; default 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter: Option<f64>,
    /// How deep a pin reaches into each part, in mm; default 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// How much wider the holes are than the pins, in mm; default 0.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<f64>,
}

/// Push or pull a Face along its normal. On a Sketch Face this creates a new Body;
/// on a Body Face it moves the Face (positive = outward, negative = inward).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PushPull {
    /// Id of a Sketch Face or of a Face of a Body.
    pub face: EntityId,
    /// Distance in mm.
    pub distance: f64,
}

/// Add a guide, a construction aid that is never printed or exported: an infinite
/// guide line through `point` along `direction`, or a guide point at `point` when
/// `direction` is omitted. Tools snap to guides and to where guide lines cross Edges
/// and other guide lines. Guides are listed under `guides` in get_scene; delete them
/// with delete, and move, rotate or scale them like other entities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AddGuide {
    /// A point [x, y, z] in mm on the guide line, or the guide point.
    pub point: [f64; 3],
    /// Direction [x, y, z] of a guide line; need not be normalized. Omit for a guide point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f64; 3]>,
}

/// Put Bodies and Groups into a new Group (its id is returned as `created`). The new
/// Group takes the place of the first id: it goes into the Group that one was in, or
/// the top level. No id may lie inside another listed Group. move, rotate, scale,
/// delete and set_visible on a Group act on everything inside it; Bodies in Groups are
/// still edited on their own (push_pull, boolean, drawing on Faces).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MakeGroup {
    /// Ids of Bodies and Groups (not Sketch Faces, Edges or guides).
    pub ids: Vec<EntityId>,
    /// Name of the Group; default "Group N".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Dissolve a Group: its children go into the Group it was in, or the top level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Ungroup {
    /// Id of the Group.
    pub id: EntityId,
}

/// Put Bodies and Groups into an existing Group, at its end, or at the top level when
/// `group` is omitted. A Group cannot go into itself or into a Group inside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetGroup {
    /// Ids of Bodies and Groups.
    pub ids: Vec<EntityId>,
    /// Id of the receiving Group; omit for the top level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<EntityId>,
}

/// Rename a Body or Group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rename {
    /// Id of the Body or Group.
    pub id: EntityId,
    /// The new name; must not be blank.
    pub name: String,
}

/// Show or hide Bodies and Groups. Hidden Bodies, and all Bodies inside a hidden Group,
/// are not drawn, picked, snapped to or exported to STL; get_scene marks them `hidden`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetVisible {
    /// Ids of Bodies and Groups.
    pub ids: Vec<EntityId>,
    pub visible: bool,
}

/// Give Bodies or single Faces a color, for prints in several colors. A Group passes it on to
/// every Body in it, and a whole Body forgets the colors its Faces had. export_3mf writes the
/// colors, STL has none. get_scene shows them as `color`, on a Face only where it differs from
/// its Body. push_pull gives new walls the color of the Face. A union keeps the colors of both
/// Bodies; what subtract, intersect or cut lay open gets that of the target.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetColor {
    /// Ids of Bodies, Groups and Faces of Bodies.
    pub ids: Vec<EntityId>,
    /// The color as "#RRGGBB"; omit it to take the color away (a Face then has that of its Body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

/// Which kind of Body an import becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    /// Editable if the mesh is closed and its coplanar triangles merge into at most
    /// half as many Faces (angular parts), else Mesh (organic shapes).
    #[default]
    Auto,
    /// Polygon Faces; fails unless the mesh is closed.
    Editable,
    /// Triangles, one per Face.
    Mesh,
}

/// Add a Body made of triangles in mm (agents reading an STL file use import_stl
/// instead). The mesh is cleaned up first: vertices welded on the 0.00001 mm grid,
/// degenerate and repeated triangles dropped, triangles turned to face outward
/// consistently. Unless `keep_position` is set, the Body is placed on the ground with
/// its lowest point at z = 0 and centred on the origin in x and y. An Editable Body can
/// be push/pulled and drawn on; a Mesh Body (kind "mesh" in get_scene) can be moved,
/// rotated, scaled, deleted and used in booleans. Use repair for meshes with holes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportMesh {
    /// Name of the Body; default "Imported body".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Vertex positions [x, y, z] in mm.
    pub vertices: Vec<[f64; 3]>,
    /// Triangles as three indices into `vertices`, counter-clockwise seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// Keep the coordinates instead of placing the Body on the ground (default false).
    #[serde(default)]
    pub keep_position: bool,
    /// auto (default), editable or mesh.
    #[serde(default)]
    pub kind: ImportKind,
    /// If the mesh holds several closed parts, make a Body of each, in a Group called
    /// `name`, as separate does; `created` then lists the Group first. Default false: one Body.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub separate: bool,
    /// The color of the Body as "#RRGGBB"; default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Colors of single triangles, one entry for each, null for that of the Body; omit it if
    /// none differs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Option<Color>>,
}

impl ImportMesh {
    /// How many closed parts the mesh holds; 1 if it is one Body in any case.
    pub fn part_count(&self) -> usize {
        crate::document::cleaned(self).map_or(1, |(mesh, _)| mesh.parts().closed.max(1))
    }
}

/// Turn a Body into an Editable Body (coplanar triangles merged into polygon Faces;
/// fails unless it is Manifold) or into a Mesh Body (one triangle per Face). Faces get
/// new ids.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConvertBody {
    /// Id of the Body.
    pub id: EntityId,
    /// editable or mesh.
    pub to: crate::scene::BodyKind,
}

/// Repair a Body's mesh: weld vertices, drop degenerate and repeated triangles, walls inside
/// the solid and fins, keep parts that touch apart, turn triangles to face outward
/// consistently, fill holes and unite parts that overlap (to keep those apart use separate
/// instead). A Manifold Body stays as it is. What cannot be repaired
/// without guessing stays, too: get_scene shows it (`manifold`, `manifold_issue`,
/// `problem_places`). An Editable Body stays editable if it can.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Repair {
    /// Id of the Body.
    pub id: EntityId,
}

/// Take Bodies that hold several closed parts apart, such as an imported file with a box and
/// its lid: every part becomes a Body of its own, called after the Body with a number, in a
/// Group with the Body's name. Parts that touch are told apart; a cavity belongs to the part
/// around it. Nothing moves. The Body itself is removed; `created` lists each Group, followed
/// by its Bodies. Bodies with one part stay as they are; fails if no Body has several.
/// To divide a Body along a plane use cut.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Separate {
    /// Ids of Bodies or Groups.
    pub ids: Vec<EntityId>,
}

/// Put a template the user has saved into the scene (list_templates names them; for the
/// outlines that come with Cadget use draw_outline). It keeps the size it was saved in. The
/// middle of its underside goes to `point`, its bottom onto the plane with `normal`. Bodies and
/// Groups stay on their own, also where they touch others; Sketch Faces inside a Body Face
/// with the same normal are imprinted into it as by draw_circle. `created` lists Groups and
/// Bodies first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceTemplate {
    /// Name of the template.
    pub name: String,
    /// Where the middle of its underside goes [x, y, z] in mm; default the origin.
    #[serde(default)]
    pub point: [f64; 3],
    /// The direction that is up for the template; default [0, 0, 1]. Use a Face's normal to
    /// put it on that Face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Direction of the template's x axis; default as for draw_rectangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
    /// What is in it, as [`crate::template_of`] makes it. Whoever takes the Command puts it
    /// in; agents only give the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub content: Option<Arc<Scene>>,
}

/// Delete a Body, Sketch Face, loose Edge, guide or Group (with everything inside it).
/// A Group left empty is removed too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Delete {
    /// Id of the Body, Sketch Face, loose Edge, guide or Group.
    pub id: EntityId,
}

/// Move Bodies, Sketch Faces, loose Edges or guides by `offset`. With `copy`, the copies move and the originals
/// stay; each copy gets new ids for itself and all its Faces (returned as `created`, in the
/// order of `ids`). Moved Bodies never merge with Bodies they touch; use boolean for that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Move {
    /// Ids of Bodies, Groups, Sketch Faces, loose Edges or guides (not Faces of a Body).
    pub ids: Vec<EntityId>,
    /// Translation [x, y, z] in mm.
    pub offset: [f64; 3],
    /// Move copies and keep the originals (default false). A copy may stay in place.
    #[serde(default)]
    pub copy: bool,
}

/// Rotate Bodies, Sketch Faces, loose Edges or guides by `angle` degrees about the axis through `center` along
/// `axis`. Positive angles turn counter-clockwise when looking against `axis` (right-hand
/// rule; with axis [0, 0, 1], counter-clockwise seen from above). Multiples of 90° are exact.
/// `copy` works as in move: the rotated copies get new ids, the originals stay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rotate {
    /// Ids of Bodies, Groups, Sketch Faces, loose Edges or guides (not Faces of a Body).
    pub ids: Vec<EntityId>,
    /// A point on the rotation axis [x, y, z] in mm.
    pub center: [f64; 3],
    /// Direction of the rotation axis [x, y, z]; need not be normalized.
    pub axis: [f64; 3],
    /// Angle in degrees.
    pub angle: f64,
    /// Rotate copies and keep the originals (default false).
    #[serde(default)]
    pub copy: bool,
}

/// What place_on_plane fails with when everything already lies where it would put it.
pub const ALREADY_PLACED: &str = "already lies on the plane";

/// Put Bodies, Groups, Sketch Faces or loose Edges onto a plane, by default the ground
/// (z = 0), keeping their orientation: they move along the plane's normal until their
/// lowest point touches it, from the side the normal points to (also up from below).
/// They do not move sideways. With `face`, a Face of one of the Bodies, they are first
/// turned about that Face's centre so the Face points against the plane's normal, then
/// moved so the Face lies on the plane (other parts of a concave Body may then reach
/// through it). The plane is `onto`, a Face of a Body not being placed (its plane and
/// outward normal), or the plane through `point` with `normal`. Guides in `ids` move
/// along but do not count for the lowest point. Fails if nothing would change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceOnPlane {
    /// Ids of Bodies, Groups, Sketch Faces, loose Edges or guides (not Faces of a Body).
    pub ids: Vec<EntityId>,
    /// A Face of one of the Bodies (or of a Body in a listed Group) to lay onto the plane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<EntityId>,
    /// A Face of another Body whose plane to place onto; not together with point or normal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onto: Option<EntityId>,
    /// A point on the plane [x, y, z] in mm; default [0, 0, 0].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<[f64; 3]>,
    /// The plane's normal, pointing to the side the entities end up on; default [0, 0, 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Place on the other side of the plane, against its normal: behind the `onto` Face
    /// (into its Body, or under a thin plate), or below the ground (default false).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
}

/// Scale Bodies, Sketch Faces, loose Edges or guides about `center` by one factor per world axis
/// ([2, 2, 2] doubles every size, [1, 1, 0.5] halves heights). A negative factor mirrors
/// across the plane through `center`; Faces are turned so Bodies stay outward. Fails if a
/// factor is zero or an Edge would shrink below the merge tolerance (1e-5 mm).
/// `copy` works as in move: the scaled copies get new ids, the originals stay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Scale {
    /// Ids of Bodies, Groups, Sketch Faces, loose Edges or guides (not Faces of a Body).
    pub ids: Vec<EntityId>,
    /// The point that stays in place [x, y, z] in mm.
    pub center: [f64; 3],
    /// Factors along X, Y and Z.
    pub factors: [f64; 3],
    /// Scale copies and keep the originals (default false).
    #[serde(default)]
    pub copy: bool,
}

/// Scale one Face in its own plane; the Faces around it follow and lean. This makes tapered
/// shapes from straight ones: the top of a cylinder at factor 0.5 gives a truncated cone, at 0 a
/// cone with a tip; the top of a box a pyramid; the floor of a round pocket, made smaller, a
/// countersink. Works on a Face of an Editable Body and on a Sketch Face (there not with 0).
/// The Face keeps its id unless it becomes a tip. Fails if a Face beside it would not stay flat
/// or the Body would run into itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScaleFace {
    /// Id of a Face of a Body or of a Sketch Face.
    pub face: EntityId,
    /// 2 doubles the Face, 0.5 halves it, 0 shrinks it to a tip. Not negative.
    pub factor: f64,
    /// The point that stays in place [x, y, z] in mm; default the middle of the Face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<[f64; 3]>,
}

/// Rotate one Face of an Editable Body about an axis. The Face keeps its shape; the Faces around
/// it keep their other corners and follow the Edges they share with it. This makes slanted walls
/// and wedges: the top of a box about one of its Edges, or a wall about its lower Edge. A Face
/// beside it that cannot stay flat, such as the sides of a cylinder under a tilted top, falls into
/// flat pieces with new ids; only undo joins them again. The Face keeps its id. Fails if the Body
/// would run into itself, and for a single strip of a rounding or a cylinder. For whole Bodies and
/// Sketch Faces use rotate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RotateFace {
    /// Id of a Face of a Body.
    pub face: EntityId,
    /// A point on the rotation axis [x, y, z] in mm.
    pub center: [f64; 3],
    /// Direction of the rotation axis [x, y, z]; need not be normalized. In the plane of the Face
    /// it tilts, along its normal it twists.
    pub axis: [f64; 3],
    /// Angle in degrees, counter-clockwise seen against the axis.
    pub angle: f64,
}

/// Chamfer Edges of an Editable Body: a flat strip replaces each Edge, `size` away from it on
/// both Faces. Outer Edges lose material, inner ones (between a wall and a floor) gain some.
/// Name the Edges by `points` on them or by `faces` whose Edges are all meant; without either
/// all sharp Edges of the Body are chamfered. Only Edges where the surface bends by more than
/// 30° count. Edges that run on from a named one with a bend of less than 30° come along: one
/// point takes a whole round rim. Where all Edges of a corner are chamfered, it gets a flat
/// triangle. Fails, changing nothing, if there is not enough room for `size`. The strips are
/// ordinary Faces with new ids; only undo takes them back. Do all Edges that meet at a corner in
/// one call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChamferEdges {
    /// Id of the Body.
    pub body: EntityId,
    /// Distance from the Edge on both Faces in mm.
    pub size: f64,
    /// Points on Edges [x, y, z] in mm, such as the middle of each, at most 0.1 mm away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 3]>,
    /// Ids of Faces of the Body: all sharp Edges around them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<EntityId>,
}

/// Round Edges of an Editable Body with the radius `size`. Outer Edges lose material, inner
/// ones (between a wall and a floor) gain some. Name the Edges by `points` on them or by
/// `faces` whose Edges are all meant; without either all sharp Edges of the Body are rounded.
/// Only Edges where the surface bends by more than 30° count. Edges that run on from a named
/// one with a bend of less than 30° come along: one point takes a whole round rim. Where all
/// Edges of a corner are rounded, it becomes a piece of a sphere. Fails, changing nothing, if
/// there is not enough room for `size`. The rounding is made of flat Faces with new ids; only
/// undo takes it back. Do all Edges that meet at a corner in one call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoundEdges {
    /// Id of the Body.
    pub body: EntityId,
    /// Radius in mm.
    pub size: f64,
    /// Points on Edges [x, y, z] in mm, such as the middle of each, at most 0.1 mm away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 3]>,
    /// Ids of Faces of the Body: all sharp Edges around them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<EntityId>,
}

/// What a Command changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub created: Vec<EntityId>,
    pub modified: Vec<EntityId>,
    pub removed: Vec<EntityId>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CommandError {
    #[error("no entity with id {0:?}")]
    NotFound(EntityId),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("unknown command '{0}'")]
    UnknownCommand(String),
    #[error("bad arguments: {0}")]
    BadArguments(String),
}

/// Machine-readable description of one Command, e.g. for an MCP tool list.
#[derive(Clone, Debug, Serialize)]
pub struct CommandSpec {
    pub name: &'static str,
    pub description: String,
    pub params_schema: serde_json::Value,
}

fn spec<T: JsonSchema>(name: &'static str) -> CommandSpec {
    let mut schema = serde_json::to_value(schema_for!(T)).expect("schema serializes");
    let description = schema
        .as_object_mut()
        .and_then(|o| o.remove("description"))
        .and_then(|d| d.as_str().map(str::to_owned))
        .unwrap_or_default();
    CommandSpec {
        name,
        description,
        params_schema: schema,
    }
}

impl Command {
    pub fn specs() -> Vec<CommandSpec> {
        vec![
            spec::<DrawRectangle>("draw_rectangle"),
            spec::<DrawCircle>("draw_circle"),
            spec::<DrawOutline>("draw_outline"),
            spec::<DrawSphere>("draw_sphere"),
            spec::<Thread>("thread"),
            spec::<DrawLine>("draw_line"),
            spec::<PushPull>("push_pull"),
            spec::<Boolean>("boolean"),
            spec::<Cut>("cut"),
            spec::<Delete>("delete"),
            spec::<Move>("move"),
            spec::<Rotate>("rotate"),
            spec::<Scale>("scale"),
            spec::<ScaleFace>("scale_face"),
            spec::<RotateFace>("rotate_face"),
            spec::<ChamferEdges>("chamfer_edges"),
            spec::<RoundEdges>("round_edges"),
            spec::<PlaceOnPlane>("place_on_plane"),
            spec::<AddGuide>("add_guide"),
            spec::<MakeGroup>("group"),
            spec::<Ungroup>("ungroup"),
            spec::<SetGroup>("set_group"),
            spec::<Rename>("rename"),
            spec::<SetVisible>("set_visible"),
            spec::<SetColor>("set_color"),
            spec::<ImportMesh>("import_mesh"),
            spec::<ConvertBody>("convert_body"),
            spec::<Repair>("repair"),
            spec::<Separate>("separate"),
            spec::<PlaceTemplate>("place_template"),
        ]
    }

    /// Builds a Command from a tool call: a command name and its JSON arguments.
    pub fn from_call(name: &str, args: serde_json::Value) -> Result<Command, CommandError> {
        if !Self::specs().iter().any(|s| s.name == name) {
            return Err(CommandError::UnknownCommand(name.into()));
        }
        let mut obj = match args {
            serde_json::Value::Object(o) => o,
            serde_json::Value::Null => Default::default(),
            other => {
                return Err(CommandError::BadArguments(format!(
                    "expected an object, got {other}"
                )));
            }
        };
        obj.insert("command".into(), name.into());
        serde_json::from_value(obj.into()).map_err(|e| CommandError::BadArguments(e.to_string()))
    }

    pub fn name(&self) -> &'static str {
        match self {
            Command::DrawRectangle(_) => "draw_rectangle",
            Command::DrawCircle(_) => "draw_circle",
            Command::DrawOutline(_) => "draw_outline",
            Command::DrawSphere(_) => "draw_sphere",
            Command::Thread(_) => "thread",
            Command::DrawLine(_) => "draw_line",
            Command::PushPull(_) => "push_pull",
            Command::Boolean(_) => "boolean",
            Command::Cut(_) => "cut",
            Command::Delete(_) => "delete",
            Command::Move(_) => "move",
            Command::Rotate(_) => "rotate",
            Command::Scale(_) => "scale",
            Command::ScaleFace(_) => "scale_face",
            Command::RotateFace(_) => "rotate_face",
            Command::ChamferEdges(_) => "chamfer_edges",
            Command::RoundEdges(_) => "round_edges",
            Command::PlaceOnPlane(_) => "place_on_plane",
            Command::AddGuide(_) => "add_guide",
            Command::Group(_) => "group",
            Command::Ungroup(_) => "ungroup",
            Command::SetGroup(_) => "set_group",
            Command::Rename(_) => "rename",
            Command::SetVisible(_) => "set_visible",
            Command::SetColor(_) => "set_color",
            Command::ImportMesh(_) => "import_mesh",
            Command::ConvertBody(_) => "convert_body",
            Command::Repair(_) => "repair",
            Command::Separate(_) => "separate",
            Command::PlaceTemplate(_) => "place_template",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_spec_with_description_and_roundtrips_from_call() {
        for s in Command::specs() {
            assert!(!s.description.is_empty(), "{} lacks a description", s.name);
            assert_eq!(s.params_schema["type"], "object");
        }
        let c = Command::from_call(
            "push_pull",
            serde_json::json!({"face": 3, "distance": 0.01}),
        )
        .unwrap();
        assert_eq!(
            c,
            Command::PushPull(PushPull {
                face: EntityId(3),
                distance: 0.01
            })
        );
        assert_eq!(c.name(), "push_pull");
    }

    #[test]
    fn unknown_and_malformed_calls_are_rejected() {
        assert!(matches!(
            Command::from_call("explode", serde_json::json!({})),
            Err(CommandError::UnknownCommand(_))
        ));
        assert!(matches!(
            Command::from_call("push_pull", serde_json::json!({"face": "x"})),
            Err(CommandError::BadArguments(_))
        ));
    }
}
