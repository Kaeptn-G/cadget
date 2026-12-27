# Cadget

A lightweight direct-modeling CAD tool for 3D printing that an AI agent can drive and reshape.

## Geometry

**Body**:
A closed, self-contained solid that never merges with other Bodies just by touching them.
_Avoid_: Object, solid, part, mesh

**Editable Body**:
A Body made of Faces that supports push/pull and drawing on its Faces.

**Mesh Body**:
A Body kept as raw triangles (typically an imported organic STL); it can be transformed and used in booleans but not push/pulled.
_Avoid_: Imported mesh, triangle soup

**Group**:
A named, nestable collection of Bodies and other Groups.
_Avoid_: Component, assembly, folder

**Face**:
A planar polygon, possibly with holes, bounding a Body or lying loose in a Sketch.
_Avoid_: Polygon, surface, triangle

**Edge**:
A straight segment between two vertices that bounds one or more Faces.
_Avoid_: Line (Line is the tool that draws Edges)

**Curve**:
A run of Edges that remembers its analytic origin (circle or arc), so it can be selected and edited as one.
_Avoid_: Arc entity, polyline

**Sketch**:
Loose Edges and Faces that are not yet part of a Body.
_Avoid_: Drawing, 2D geometry

**Guide**:
A construction aid that is never printed or exported: an infinite guide line, or a guide point, used to measure off and to snap to.
_Avoid_: Construction line, helper line, reference geometry

**Template**:
Something ready to be put into any model: a flat outline that comes with Cadget, drawn in any size, or Bodies, Groups and Sketch Faces the user has saved.
_Avoid_: Component, library part, preset, stencil

**Section**:
A plane that hides one side of the Bodies it opens and shows the material it passes through; it changes no Body.
_Avoid_: Clipping plane, cross-section

**Cut**:
Dividing a Body along a plane into two Bodies.
_Avoid_: Slice, split (a Line splits a Face)

**Separate**:
Taking a Body that holds several closed parts apart into one Body per part, together in a Group.
_Avoid_: Split (a Line splits a Face), Cut (which divides along a plane), explode

**Pin**:
A loose dowel that joins the two parts of a Cut; a Body of its own that fits a hole in each part.
_Avoid_: Peg, connector, dowel

**Thread**:
The helical ridge of a screw, right-handed: outside on a rod, which is a Body of its own, or inside a hole of a Body.
In the code the word also stands for threads of the operating system; there it is `std::thread` or "another thread", while the screw kind is in `thread.rs`.
_Avoid_: Screw (which also has a head), helix, tap

**Chamfer**:
A flat strip in place of an Edge, equally far from it on both Faces; at an inner Edge it adds material.
_Avoid_: Bevel

**Rounding**:
A round strip in place of an Edge, with a radius; at an inner Edge it adds material.
_Avoid_: Fillet, blend

**Clearance**:
How much wider in diameter a hole is than the Thread or Pin that goes into it.
_Avoid_: Tolerance (which is about precision), gap, play

**Manifold**:
The property of a Body being watertight and printable: every Edge borders exactly two Faces, and the surface encloses a volume and does not pass through itself.
_Avoid_: Watertight, solid (as adjective)

## Precision

**Merge Tolerance**:
The distance below which two vertices are considered the same point.
_Avoid_: Epsilon, snap distance

**Chord Tolerance**:
The maximum allowed distance between a Curve's true shape and its polygonal Edges.
_Avoid_: Resolution, segment count

**Grid Step**:
The spacing used for snapping input to the grid.
_Avoid_: Resolution

## Interaction

**Command**:
A named, serializable request to change or query the model, described by a schema.
_Avoid_: Action, operation, tool call

**Command Bus**:
The single path through which every Command from any source is executed.

**Transaction**:
A sequence of Commands that undo and redo treat as one step.
_Avoid_: Batch, undo group

**Tool**:
An interactive mode of the UI that turns mouse and keyboard input into Commands (e.g. Line, Push/Pull).
_Avoid_: Command (a Tool produces Commands)

**Action**:
Something the user can start with a key or a menu entry, such as a Tool, a view or Save; only some lead to a Command.
_Avoid_: Command, shortcut

**Hotkey**:
The key, with the modifiers held for it, that starts an Action.
_Avoid_: Shortcut, keybinding

**Inference**:
A point, direction or alignment the cursor snaps to while a Tool runs (origin, endpoint, midpoint, axis, edge, face).
_Avoid_: Snap point, magnet

**Measurement Input**:
Typed values that set the exact dimension of the active Tool's operation.
_Avoid_: VCB, value box

## Customization

**Profile**:
A named, shareable bundle of layout, hotkeys, Panels, Scripts and Macros.
_Avoid_: Theme, preset, config

**Panel**:
A user-defined UI element declared from a fixed widget set.
_Avoid_: Widget, window, plugin

**Script**:
A sandboxed Luau file that defines a Tool, Panel behaviour or Macro.
_Avoid_: Plugin, extension, addon

**Macro**:
A Script that runs a fixed sequence of Commands as one Transaction.

**Customize Mode**:
The explicitly enabled state in which the Agent may change Profiles and Scripts.
_Avoid_: Dev mode, edit mode

## Agents

**Agent**:
An external or built-in AI model that issues Commands through MCP or the chat panel.
_Avoid_: Bot, assistant, AI
