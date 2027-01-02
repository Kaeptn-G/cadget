# Cadget — Product Requirements

What Cadget does as of this commit, and why. What is wanted but not built is only listed under [Planned](#planned); the
details are in the [issues](https://github.com/Kaeptn-G/cadget/issues). Agreed in a design interview on 2026-12-18 and
kept up to date since.

## Problem

Drawing shapes and pushing or pulling them into solids is the fastest way for non-engineers to
build simple functional parts. For 3D printing it needs more than it usually comes with: fine
features must not snap together or merge, parts that touch must stay separate, STL must work
well in both directions, and an AI agent should be able to drive and extend the tool.
Parametric CAD is precise but heavy and slow to learn.

## Goal

A lightweight, local, cross-platform CAD tool for 3D printing with direct push/pull modeling that
models at 0.01 mm precision, always produces printable (manifold) files, and can be
driven by the user's AI agent of choice.

## Users

Primarily the author (maker, 3D printing hobbyist). Released as open source
(Apache-2.0) for the same audience.

## Platforms

Windows, Linux (Debian/Ubuntu), macOS (Apple Silicon and Intel; not built after 0.1.5
until someone tests it on a Mac). One native binary per platform. Graphics via Vulkan / Metal / DX12, OpenGL fallback.

## Core requirements

### Modeling
- Direct modeling: draw lines, rectangles, circles/polygons on the ground plane or on faces,
  then push/pull faces into solids; spheres are made directly as Bodies. No feature history, no parametric constraints.
- Geometry lives in **Bodies**; Bodies can be organized in (nested) **Groups**. Bodies never
  merge just because they touch. Loose sketch geometry becomes a Body on its first push/pull.
- Boolean operations between Bodies: union, subtract, intersect; one Body may take
  several others in one step.
- **Templates**: flat outlines that come with Cadget (hexagon, slot, rounded rectangle, teardrop,
  keyhole, D shape), drawn in any size, and Bodies, Groups and Sketch Faces the user has saved, placed in
  the size they were saved in.
- Chamfers and Roundings along the Edges of a Body, inner ones too, by one size for all picked at once.
- Manifold check (and repair where possible); export always warns about non-manifold Bodies.
- Move/copy, rotate, scale, place on a plane (drop onto the ground or a Face, or lay a chosen
  Face flat), measure (tape), select, delete, undo/redo.
- **Guides** (infinite guide lines and guide points) for laying out positions: made with the
  tape measure or by agents, saved with the project, never printed or exported.
- No components (shared-geometry instances) in the MVP.

### Precision
- Internal coordinates: `f64`, unit millimetre. Inches are not supported.
- Vertex merge tolerance ≈ 1e-5 mm, so features down to 0.01 mm never collapse.
- Lengths are shown to 0.01 mm. Values set by mouse are rounded to a step that follows the zoom, never finer
  than 0.01 mm.
- Circles and arcs are stored as polygons whose segment count follows a **chord tolerance** of 0.01 mm; agents can give
  the number of segments of a circle instead. The center is recognized from the corners.

### Files
- Native project format `.cadget`: versioned, ZIP containing JSON.
- File → New (`Ctrl+N`) starts an empty project, which counts as saved. File → Open recent lists the
  last 10 projects opened or saved. Both ask about unsaved changes first, as Open does.
- File → Quit (`Ctrl+Q`) closes Cadget as the button of the window does, with the same question. It is there on every
  system, because some desktops (tiling ones such as Hyprland) give windows no buttons.
- Import of STL (binary and ASCII) and 3MF. Export as 3MF or STL (binary; ASCII for agents).
- One import (`Ctrl+I`, or files dragged into the window) for both formats, also mixed. Several files stand side by side.
- The import merges coplanar triangles into Faces when the mesh is suitable (an **Editable
  Body**); otherwise it becomes a **Mesh Body** that can be transformed and used in booleans
  but not push/pulled. Conversion can be requested manually.
- STL has no unit: values are taken as mm, and the import is placed on the ground (lowest point
  at z = 0, centred on the origin in x and y). On import vertices are welded on the 0.00001 mm
  grid (which also removes float32 noise such as 12.3500004), degenerate and repeated triangles
  are dropped and triangles are turned outward consistently (a cavity inward). A mesh becomes Editable when it is closed and merging coplanar triangles
  at least halves the number of Faces.
- A mesh with several closed parts, as in many STL files: the import asks, once for all files, whether to
  **Separate** them (a Body per part, numbered, in a Group named after the file or the object, in the open Group
  if there is one) or to keep one Body per mesh. Parts a 3MF file tells apart itself are no question. Parts that touch along edges or faces count one
  by one, a cavity belongs to its part. The same can be done later with Edit → Separate into parts
  or in the outliner. Agents pass `separate`; without it they get one Body.
- Repair keeps parts that touch apart, drops faces left over (repeats, walls inside the solid,
  fins), adds missing ones and fills holes of any size. A manifold Body stays as it is.
- A Body whose surface passes through itself is not manifold: it is marked, listed and exported
  like one with holes. That includes several parts in one Body that overlap, as in many STL files.
  Parts that only touch, or reach less than 0.0001 mm into each other (more in Bodies larger than
  200 mm, whose numbers are rounded more), do not count. Repair unites closed parts that overlap.
  It leaves what is not clear: a part that passes through itself, a hole that sticks out of its
  part, and overlaps thinner than 0.05 mm on average, where parts are rather meant to touch
  (an inlay, a pin in its hole); Separate takes those apart. What
  could only be guessed stays, too: the status line says how many places are left, they are marked
  red, also through the Body, and a card zooms from one to the next until the Body changes.
- Export warns about non-manifold Bodies (open edges and lines where the surface passes
  through itself are drawn red, the outliner marks them ⚠)
  and lets the user export anyway; agents must pass `force`.
- One export (`Ctrl+E`) for both formats: the file dialog offers 3MF and STL, first the one used
  last (`export_format` in `settings.json`), at the start 3MF. The extension of the chosen file
  decides, because the dialogs do not report the filter; without a known extension the format
  offered first is used and its extension added, but then no existing file is replaced.
- 3MF holds the unit and the names. A top-level Group becomes one object with a named part per
  Body in it (Bodies of nested Groups too, because slicers know no parts of parts), so its
  Bodies keep their places relative to each other; any other Body is an object of its own.
  Hidden Bodies, Sketches and Guides are left out.
- Colors: a Body has a color or none (the usual look), and single Faces can differ from it. 3MF holds them as base
  materials, or as a color group that each triangle refers to if Faces have colors of their own; slicers offer to
  match them to filaments. A Body without any color refers to none; the plain Faces of a Body with colored ones are
  written in light gray, as the format wants a color for all of its triangles then. Cadget knows no filaments, because which of them are
  loaded is up to the slicer. STL has no colors: the status line says so when some are lost.
- 3MF import keeps units, names and places. Every object becomes a Body, or a Group if it has several parts (a Group in a
  Group if they are nested), at the top level or in the open Group, without a Group for the file. The file is centred and
  placed on the ground as one whole, because its objects may belong together. What has no name gets that of the file.
- Colors of a 3MF file: those of the format (base materials, color groups, composites by their largest share, layers by
  the topmost), and of slicers the filaments, whose numbers mean nothing without their colors. The brush counts first, then the
  color of the triangle, then that of the object, then its filament. A file that names no filament gets no color from one.
  What does not show at all (alpha 0) is no color, and neither is the light gray Cadget writes for it.
- Parts only a slicer knows: negative volumes are subtracted from the parts of their object without asking, as that is
  what would be printed. If that fails, or there is nothing to subtract from, they become hidden Bodies. Modifiers, support
  blockers and enforcers and objects for support become hidden Bodies. Print settings are left out. The status line says
  how many were subtracted or hidden.
- Known limits of 3MF import: a triangle a brush divided into several colors gets the one that covers most of it, and the
  status line says so (#47); pictures on surfaces are left out; more than 20 million triangles are refused.
- Performance target: a 1-million-triangle STL renders smoothly.

### Navigation and hotkeys
- The keys below are the defaults. Every action (tools, views, files, edit, switches) can get another
  key, or none, in Edit → Hotkeys… or in `hotkeys.json` in the config directory. Fixed are `Esc`,
  `Enter`, `Backspace`, the arrow keys, `Tab`, `Alt` tapped, `Ctrl+C`/`Ctrl+V`/`Ctrl+X` and the
  mouse. Toolbar, menus, tooltips and hints show the keys as they are now. A key goes by what it
  types, so it follows the keyboard layout.
- Mouse: middle = orbit about the point under the cursor, Shift+middle = pan, wheel = zoom to
  cursor; a point on the ground far behind the view centre (near the horizon) is not used, so
  neither orbit nor zoom flies off.
- Touchpad: a switch beside Snap and Glass (View menu and search too, a key can be given) says whether two fingers
  are a wheel or move the view. It is remembered and off at first; nothing is detected, as the systems do not tell a
  touchpad from a wheel reliably. Off, everything is as above. On: two fingers side by side = pan, pulled apart =
  zoom to cursor, turned around each other = turn about the vertical through the point under the cursor, by the
  angle of the fingers; `Shift` + two fingers = orbit about the point under the cursor, `Ctrl` + two fingers = zoom.
  What the fingers do first is what they do until they lift: they always do a little of everything. The middle button
  works in both. The gestures also work in the middle of a tool. Which way panning goes is up to the scroll
  direction set in the system.
- Views: `1`–`7` front/back/left/right/top/bottom/iso, `0` toggles ortho/perspective,
  `F` zooms to selection.
- `V` (View menu and Glass button too) makes all Bodies transparent for this run: glass Faces, hidden edges
  faint, so cavities and Bodies inside others show. What Bodies hide then attracts the cursor
  too, and hidden loose Edges and guides can be clicked; of Faces picking still takes the
  frontmost. Agents pass `transparent` to `render_view`.
- Tools: `L` line, `R` rectangle, `C` circle, `K` sphere, `H` thread, `P` push/pull, `U` edges, `M` move (Alt tap = copy),
  `Q` rotate, `S` scale, `T` tape measure, `B` boolean, `X` section, `I` color, `G` drop, `D` lay flat,
  `E` templates, `Space` select,
  `Esc` cancel.
- Drop `G`: a selection goes straight onto the ground at once, keeping its orientation; without
  one, a click on a Body drops it. Lay flat `D`: a click on a Face of a Body (of the selection,
  if it holds that Body) turns it so that Face lies on the ground. After either, a click on a
  Face of another Body puts what was placed onto that Face's plane instead (Lay flat turning
  the same Face against it), as one undo step; an `Alt` tap switches to the other side of the
  plane. Both move only along the plane's normal, never sideways. Also in the Edit menu.
- Thread `H`: a click sets the middle on a Face or the ground, then the length is dragged or typed. A card
  switches between rod and hole (an `Alt` tap does too) and holds the size: the metric threads M3 to M20,
  coarse and fine, or any diameter and pitch; right-handed, no inches. A rod is a new Body of exactly
  that diameter; a hole is cut into the clicked Body in one undo step and is wider by the Clearance
  (0.3 mm in diameter at first). Size and Clearance are remembered. A hole as deep as the
  Body or deeper is open at both ends. Below M6 the card says that a heat-set insert usually holds better.
- Edges `U`: chamfers or rounds Edges of an Editable Body; a card switches between the two (an `Alt` tap does too).
  A click takes an Edge, or leaves it out again; Edges that run on with a bend of less than 30° come along, so a
  round rim is one click. A click on a Face takes all its Edges, one with `Ctrl` held all of the Body, which lights up;
  "Whole body" in the card does so without `Ctrl`, and `Ctrl+A` works too. Only Edges where the
  surface bends by more than 30° can be picked, and only of one Body at a time. The result is previewed at once with
  the size used last (1 mm at first); a typed value or the field in the card changes it, Enter, Apply or `U` takes it
  as one undo step, `Esc` drops it. The tool stays. A size that does not fit is refused, never made smaller: the
  Edges turn red, the status bar says why. The size is the distance from the Edge on both Faces, or the radius. Where
  all Edges of a corner are picked, a Chamfer gets a flat triangle and a Rounding a piece of a sphere; two meet in a
  mitre; one runs through to the Face at its end. The new Faces are ordinary ones; only undo takes them back.
- Copy and paste: `Ctrl+C` copies the selection; `Ctrl+V` hangs a copy on the cursor, held at the
  middle of its underside, with Move. A click puts it down, typed values count from the original,
  `Esc` gives it up. The copy becomes the selection; every paste is one undo step. What is pasted
  is the original as it is by then; once deleted, it can no longer be pasted. Also in the Edit menu.
- Tools on a selection: the key (or button) of Move, Rotate, Scale and Push/Pull starts on it at
  once, as if its middle had been clicked. Move holds it at the middle of its underside, Rotate
  turns by the angle of the mouse about the middle (about Z unless an arrow key picks the axis),
  Scale goes by the distance of the mouse from the middle, Push/Pull takes the selected Sketch
  Face, or the Face under the cursor of a selected Body. The mouse or a typed value, previewed at
  once, sets the value; a click, the same key again or Enter takes it (after a number `M` is the
  unit), `Esc` stops, and a click then picks another point. The section starts through the middle
  of the selection. Boolean with two or more Bodies selected asks for the base; the others are
  applied to it in one undo step, previewed while the cursor is on a base.
- Templates `E`: a card shows the outlines that come with Cadget and below them the user's own, with
  small pictures; once one is picked it only says what it is for and names common sizes. An outline is
  placed like a circle: a click sets its middle, then the mouse pulls size (in its proportions) and
  direction (in steps of 15°, unless it snaps) or all sizes are typed. Typed sizes are exact, nothing is added for the
  print; typed before the mouse has moved, lengths and tips point up on walls. One of the user's own hangs on the
  cursor by the middle of its underside, lying on the Face below, slanted ones too, or on the ground. Each click
  puts one down as one undo step, typed degrees turn it, `Esc` puts it away. Outlines and saved Sketch Faces divide
  a Face as a circle does; Bodies stay Bodies of their own.
- Edit → Save as template… keeps the selection and asks only for a name. The user's templates are `.cadget`
  files in `templates` in the config directory; any project copied there works. A name becomes a file name every
  system takes, a taken one gets a number. The card renames and deletes; a file that cannot be read is
  marked there. Edit → Open the template folder shows the files.
- Measurement input: while a tool operation is in progress, just type values (`12.35⏎`, `20;15⏎`);
  `,` is accepted as decimal separator too (`12,35`). Digits switch views only when no operation is in progress.
- Axis lock: arrow keys (→ X, ← Y, ↑ Z); Shift locks the current inference direction.
- Inference (auto-snap) to the origin, endpoints, midpoints, circle centers, edges, guides,
  intersections of guide lines with edges and other guide lines, faces and the X/Y/Z axes (through the origin and through the operation's start point), within a capture
  radius in screen pixels. `O` puts the next point at the origin (0,0,0). Auto-snap is toggled
  with `Shift+S` (status bar and View menu too, remembered in the config directory); holding
  `Alt` held suspends it; a tap (let go within 0.4 s, no click or other key meanwhile) switches the option of the tool instead. Rounding to the Grid Step stays on either way (a Move by mouse: 0.1 mm or more wherever its two points could have slid, `cadget-app/src/slide.rs`, so that nothing ends up out of line unseen; the direction for a typed distance comes from the unrounded way if that is less than a step); axis lock and typed values
  work without auto-snap.
- What a Body, or the cut material of a Section, hides from the viewer does not attract the cursor,
  guides and loose Edges included, and a hidden loose Edge or guide cannot be clicked. The origin
  and the axes always attract; the center of a circle does as long as some of the circle is visible,
  even if the center itself is not. Bodies being moved hide nothing. With transparent Bodies (`V`)
  everything attracts.
- Tape measure `T`: from an edge or guide line it pulls a parallel guide line, from a point it
  measures to a new guide point (typed distance, or `x;y;z`); an `Alt` tap switches to
  measure only, which reports the distance and its x/y/z parts in the status bar.
  Edit → Delete all guides removes every guide as one undo step.
- Hovering a circle (its Face or one of its Edges) shows its center as a marker, so the center
  can be found and snapped to without guessing where it is.
- Selection: click selects a Body or Sketch Face; `Ctrl` adds, `Shift` toggles, `Ctrl+Shift`
  removes; dragging left to right selects what is entirely inside, right to left what the
  rectangle touches; `Ctrl+A` selects all, `Esc` clears.
- Groups: a click selects the outermost Group; a double click opens it for editing (a box marks
  it), clicks then select inside it, `Esc` or a click outside leaves it. `Ctrl+G` groups the
  selection, `Ctrl+Shift+G` ungroups. Move, rotate, scale, delete and hide act on whole Groups;
  push/pull and drawing still work on any Body's Faces, and a Body pulled while a Group is open
  goes into it.
- Outliner (right panel): the tree of Groups and Bodies; click selects (opening the Group around
  it), double click renames, drag and drop moves into another Group or to the top level, the eye
  hides or shows; hidden Bodies are not drawn, picked, snapped to or exported. The dot shows the color, two
  halves for a Group with different ones; a click on it offers twelve colors, any other and none. It colors all
  selected entries if the clicked one is among them, and every Body in a Group: a Group has no color of its own.
- What is made of a Body keeps its color: copies, separated and cut parts. Pins have none. A union keeps every
  color that is seen, so flush Faces of different colors stay apart; what subtract, intersect or a cut lays open has
  the color of the target. Push/Pull gives new walls the color of the Face, so a colored circle pulled out is a
  colored cylinder. A chamfer or rounding takes the color of the Faces beside it if they have the same, else that of
  the Body. Faces drawn on a Face start in its color. Coloring a whole Body or Group forgets the colors of its Faces.
- Color `I`: a card offers the same colors as the dot in the outliner. A click colors a Face, `Shift` + click its
  whole Body, `Alt` + click takes up the color that is there. Choosing a color with Bodies or Groups selected colors
  them at once. In a Mesh Body every triangle is a Face, so a click always colors the whole Body.
- Boolean and colors: while the Bodies at hand differ in color, the card also offers to give all of the result the
  color of the base or of the other Body (only the base if three or more are selected). Flush Faces then become one.
  Taking up a tool goes back to keeping the colors, so that none get lost unasked.
- Command palette: `Ctrl+F` or the top of the menu searches all tools, menu entries, options of the
  tools' cards and templates by parts of their names and by other words for what people want to
  do, in the language of the window. It shows their keys, what is switched on, and why something cannot
  be done now. An option that is meant comes before its tool, so that “round off” does not take up Edges set
  to chamfer. Without a search the last five used come first. An operation in progress waits behind it.
- Z is up. A ground plane at z = 0 with grid.

### Updates
- On the first start Cadget asks whether it may look for new versions. Without a yes nothing goes
  online; closing the question asks again on the next start. After a yes it looks once per date, where the
  user is, counted over restarts and all open windows (`updates.json` in the config directory): the first start of a day
  looks, also after a late evening. Help → Look for
  updates daily changes the answer, Help → Check for updates… looks at any time. `cadget mcp` never looks.
- It asks GitHub for the latest release and sends nothing about the user, the computer or the model.
  Drafts, prereleases and versions that are not newer are passed over. Being offline is only told to
  someone who asked.
- What follows depends on how Cadget was installed: the MSI and the Debian package are downloaded,
  checked and opened, after the question about unsaved changes, and then Cadget closes. For anything
  else it only shows the page of the version.
- A download counts only if its size and SHA-256 are those GitHub lists for it; it is checked again right
  before it is opened. Otherwise it is deleted. This finds broken downloads, not a hijacked account.
- An update replaces the installation where it is: the MSI finds the folder of the installed version, and
  the app passes the one it runs from.
- The MSI installs only for the user (the default, no administrator: `%LocalAppData%\Programs\Cadget`, `PATH` and
  file type of the user) or for all users (Program Files, everything for the computer). It asks only if Cadget is
  not there yet: Windows does not replace an installation of the other kind, so an update keeps to the kind, and
  everything before 0.1.8 is for all users. Changing it means uninstalling first.

### AI agent integration
- Every model change is a serializable **Command** with a name, parameters and JSON schema,
  dispatched through one **Command Bus**. The window and MCP use it, and undo builds on it.
- **MCP server**, two transports:
  - local Streamable HTTP inside the running app (127.0.0.1 only, token-protected),
    so the user watches the agent work live; Agent → Let agents connect turns it off and on at once and
    is remembered, `--no-mcp` keeps it off for one run;
  - headless stdio: `cadget mcp --file part.cadget`.
- Each agent action is one undo transaction.
- Read tools: `get_scene` (structure and dimensions), `measure` (distance between two points)
  and `render_view` (PNG of a view) so multimodal agents can check their own work.
- Agents list templates (`list_templates`) and place them (`draw_outline`, `place_template`), but
  cannot save, rename or delete them.

### Malleability
- The config directory (OS convention, e.g. `~/.config/cadget/`) holds the settings (`settings.json`), the keys
  (`hotkeys.json`) and the user's templates (`templates`).

## Explicitly out of scope
- Parametric / history-based modeling.
- Print preparation: build plate, out-of-bed warnings, overhang or wall-thickness analysis.
  That is the slicer's job (placing on a plane is a modeling aid, not print preparation).
- Inch units.
- Agent editing and recompiling the app's own source code.
- Textures, components (shared-geometry instances).

## Planned
Wanted, but not in Cadget yet. When one is built, its behaviour moves to the sections above and its line here goes.

| Topic | Issue |
| --- | --- |
| Grid step and circle accuracy as settings | [#6](https://github.com/Kaeptn-G/cadget/issues/6) |
| A tested macOS version, as an app bundle | [#11](https://github.com/Kaeptn-G/cadget/issues/11) |
| Sweeps along a path; until then the Thread tool makes the one shape of this kind | [#14](https://github.com/Kaeptn-G/cadget/issues/14) |
| Text on Faces | [#15](https://github.com/Kaeptn-G/cadget/issues/15) |
| Circles and arcs stored with center and radius | [#16](https://github.com/Kaeptn-G/cadget/issues/16) |
| Built-in AI chat | [#18](https://github.com/Kaeptn-G/cadget/issues/18) |
| Preview of agent changes, to accept or reject | [#19](https://github.com/Kaeptn-G/cadget/issues/19) |
| Scripts in Luau, and Profiles | [#20](https://github.com/Kaeptn-G/cadget/issues/20) |
| Customize Mode: agents change scripts, hotkeys and layout | [#21](https://github.com/Kaeptn-G/cadget/issues/21) |

Smaller wishes and bugs are only in the [issues](https://github.com/Kaeptn-G/cadget/issues).

## MVP
Navigation, drawing tools with snapping and typed dimensions, push/pull, move/rotate/scale,
measure, booleans, Bodies and Groups, manifold check, undo/redo, STL import/export,
`.cadget` save/load.

The MVP is done; what comes next is under [Planned](#planned).

## Quality
- Core developed test-first.
- Property tests: every operation leaves Bodies manifold; undo restores the exact prior state.
- Command replay tests: JSON command sequences against snapshots (doubles as agent-API tests).
- STL round-trip fixtures; 3MF exports are read back.
- Thin UI tests.
- CI tests on Linux and Windows for every push to `main`, pull request and release tag;
  release packaging via cargo-dist
  (`.msi` and `.deb` with menu entry, icon and `.cadget` files; shell installer elsewhere; not on
  crates.io).

## Architecture (Cargo workspace)
- `cadget-core`: geometry, scene, commands, undo. No UI, GPU or network dependencies.
- `cadget-io`: STL, 3MF, `.cadget`.
- `cadget-render`: wgpu rendering (also used headless by `render_view`).
- `cadget-agent`: tools for agents, MCP server (HTTP + stdio).
- `cadget-app`: egui UI and the `cadget` binary.
- `cadget-docs`: builds the documentation site; not part of releases.

## Conventions
Code, commits and docs in English. The window speaks English and German (`cadget-app/src/lang.rs`); what agents,
terminals and files get is English.

## State
Done: PRD, ADRs, glossary; boolean spike (ADR 0008); tracer bullet; booleans, Faces with holes,
drawing on Faces (rectangle, circle); MCP over local HTTP in the running app; inference and axis
lock (`cadget-core::inference`, markers, tooltips, dashed guides, `Shift+S`/`Alt`/`O`/arrows);
circle centers shown on hover; Move/copy (`move` Command, Move tool `M` with inference, axis
lock, typed distance or `x;y;z`, Alt tap toggles copy); Rotate (`rotate` Command, exact
quarter turns; Rotate tool `Q`: center, 0° direction, angle, with a protractor, 15° ticks,
arrow keys pick the axis, typed degrees, Alt tap toggles copy); Scale (`scale` Command with
per-axis factors, negative factors mirror; Scale tool `S`: fixed point, dragged point, target,
uniform or along an arrow-key axis, typed factor or `x;y;z`, Alt tap toggles copy); selection of
several Bodies and Sketch Faces (click, Ctrl adds, Shift toggles, Ctrl+Shift removes, window
drag → / crossing drag ←, `Ctrl+A`, `Esc` clears) used by Move, Rotate, Scale and Delete; copies
become the new selection; Scale one Face (`scale_face` Command, `cadget-core::taper`; Scale tool
set to Face, `S` again: cones, pyramids, countersinks; 0 makes a tip); Rotate one Face (`rotate_face` Command, `cadget-core::tilt`;
Rotate tool set to Face, `Q` again: slanted walls, wedges. The Face keeps its shape and turns about the point clicked;
its neighbours keep their other corners and follow the shared Edges, because a Face is what its Edges enclose. One that
cannot stay flat is folded into flat pieces, which only undo joins again. The axis is the locked one, else a level one in
the Face, about which a positive angle tips a wall outwards. Refused: a Body that would run into itself, and a strip of a
Rounding or a cylinder, recognised by going on smoothly on two sides in Faces of about its size); Scale to a target size (`cadget-core::measure`: typed lengths with a
unit, `mm`/`cm`/`m`/`in`/`"`, set the bounding-box size: one value along the locked axis or
uniformly, measured along the world axis nearest to the drag; `x;y;z` per axis, numbers and
lengths mixed; units also work in every other measurement box); planar arrangement
(`cadget-core::arrange`); loose Edges and the Line tool `L` (`draw_line` Command; a chain of
clicks or typed lengths / `x;y;z`; closed flat loops become Sketch Faces, lines across a Sketch
Face split it, loops inside one cut a hole; Edges can be selected, moved and deleted); Body
Faces split along drawn Edges (`cadget-core::sketch`: Lines across a Face or loops on it make
new Faces, neighbours share the cut points so the Body stays Manifold; rectangles and circles
crossing the edge of a Face facing the same way are imprinted the same way; a push/pull
cutter reaches 0.001 mm past the side walls it would only touch, so a notch at a Face's edge
opens that side cleanly also on turned Bodies, whose coordinates are never exact); Guides and the tape
measure (`add_guide` Command, guides in `get_scene`, the `measure` agent tool; Tape tool `T`
pulls guide lines parallel to edges and guides or measures to guide points, `Alt` tap for
measure only; Inference on guides, guide points and guide-line intersections; Delete, Move,
Rotate and Scale work on guides; guides are drawn dashed and also in `render_view`); Groups and
the outliner (`group`, `ungroup`, `set_group`, `rename`, `set_visible` Commands; Groups nest and
hold Bodies and Groups, empty ones disappear, copies keep the tree and land next to the
original; group editing by double click in the viewport; outliner with selection, renaming,
drag and drop and visibility; hidden Bodies are left out of exports); STL import
(`cadget-core::import`: weld, clean-up, orientation, hole filling, coplanar merge; `import_mesh`,
`convert_body` and `repair` Commands, `import_stl` agent tool; Mesh Bodies show only sharp
edges, cannot be push/pulled or drawn on, and stay Mesh Bodies through booleans; repair
(`cadget-core::repair`, `cadget-core::shells`: triangles around a shared edge are paired by their
angle into wedges of solid, which gives the shells; shells that touch get vertices of their own at
the same place, so the Body is Manifold and must not be welded by position again;
`cadget-core::crossings` finds where surfaces pass through each other, by the picking BVH, and
`cadget-core::unite` unites such parts by booleans) and the
`separate` Command; Repair and Separate run on another thread like the import; File → Import
`Ctrl+I`; outliner ⚠ marker with Repair and Convert; export warning dialog, `force` for
agents); 3MF export (`cadget-io::threemf`, the default of File → Export, `export_3mf` agent
tool) and import (`cadget-io::read3mf`, `cadget-io::import`, `import_3mf` agent tool); colors of Bodies (`cadget-core::color`, `set_color` Command); large meshes (meshes are shared between the scene, its copies and undo snapshots;
triangles, edges, manifold report, volume and a picking BVH are cached per mesh
(`cadget-core::cache`), and a Move, Rotate or uniform Scale passes the edge analysis on to the
new mesh; edges are grouped by sorting, not hashing (`cadget-core::edges`), and sorting and
the BVH build run in parallel; Faces store triangles and quads inline; each Body keeps shared
vertex positions and triangle indices on the GPU until its mesh changes, its Faces lit flat
from screen-space derivatives; Move, Rotate and Scale previews place Bodies with a matrix
instead of transforming them; the viewport redraws on input and otherwise every 100 ms; STL
import in the app and every agent tool run on a copy of the session on another thread
(`cadget_agent::run_detached`), which replaces the session unless it changed meanwhile; new and
changed meshes get their triangles, edges and BVH computed in the background, and are checked for
surfaces that pass through themselves there; the window shows "Checking…" meanwhile); visual design
(the viewport fills the window and the UI floats over it as cards: file chip with the menu and
undo/redo top left, tools top centre, agent status and theme button top right, outliner with
the selected Body's size, volume and Manifold state bottom left, measurement pill with snap and
axis lock bottom right; light and dark themes, following the desktop setting or picked in
View → Theme (`theme` in `settings.json`), the language of the system or the one picked in
View → Language (`language`: `system`, `en`, `de`; errors of the other crates come in English and are translated
where the window shows them, by the patterns in `lang/de/messages.json`), blue accent in light, orange in dark; the viewport
draws with the theme's `cadget_render::Palette`; a selection mixes the accent into Faces and
draws its edges in it; soft edges, where Faces of an Editable Body bend by less than 30°, are
not drawn, so cylinders look round; tool and outliner icons are stroke paths painted by egui
(`cadget-app/src/icons.rs`), so no glyph depends on the font); place on a plane
(`place_on_plane` Command: drops Bodies, Groups, Sketch Faces and Edges onto the ground, a
plane given by point and normal, or the plane of another Body's Face (`onto`), by their lowest
point; with `face` it first turns the selection about that Face's centre so the Face lies on
the plane, quarter turns exact, `back` for the other side; Drop `G` and Lay flat `D` in the
app place at once and take a Face of another Body as the target afterwards); spheres (`draw_sphere` Command: a new Editable Body of flat Faces, segments
around the equator from the chord tolerance, at most 128 by default, half as many bands, poles
exact; Sphere tool `K` works like Circle: center, then radius clicked or typed; edges between
Faces count as drawn on purpose only when the Faces are parallel within 0.001°, so the facets
meeting at a sphere's poles stay hidden); threads (`thread` Command, `cadget-core::thread`: ISO 68-1 profile, the
ridge built directly as Faces, rising over half a turn at each end; a hole is a boolean with such a thread and a
countersink where it starts, reaching 1.5 pitches past an open end, but not into the next wall. A rod is an Editable
Body, so its ends can be pulled and drawn on, and its small Faces show no soft edges. While the length
is dragged a plain cylinder is shown (`preview_thread`); `thread` in `settings.json`); CI (`.github/workflows/ci.yml`: fmt, clippy with `-D warnings`, tests on Linux and
Windows) and packaging with
cargo-dist (`dist-workspace.toml`, `.github/workflows/release.yml`: a `v*` tag builds `cadget`
for Linux x86_64/aarch64 and Windows x86_64 with shell and PowerShell
installers and publishes a GitHub Release); on Windows `cadget` is built as a GUI program
(`windows_subsystem = "windows"`), so the app opens no console window; it attaches to the console
it was started from, if any, for `--help`, `cadget mcp` and errors, and shows a startup error in a
dialog (`cadget-app/src/console.rs`).

Large meshes, measured with a 1.3-million-triangle sphere (`cargo test --release -p cadget-app
bench -- --ignored --nocapture`, Core i5-8400, 6 cores): a frame without changes takes 0.1 ms
of CPU (it took about 100 ms for 82k triangles before); a warm pick under 0.1 ms, inference
3 ms. Import 0.55 s (was 5.8 s), then once: edge analysis 0.12 s, render geometry 0.02 s
(24 MB on the GPU instead of 157 MB), BVH 0.15 s on the first pick. A committed Move 0.08 s
plus 0.02 s render geometry and the BVH again on the next pick.

Threads, measured the same way: a rod M10 × 30 (7,800 triangles) takes 1 ms and a hole of that size through a plate
70 ms; M20 × 100 (22,700 triangles) 2 ms and 200 ms. The preview takes 3 ms.

Known limits of threads: a thread is at least two pitches long, its pitch at most 0.46 of the diameter, and it has at
most 60,000 steps along the helix. The far side of a through hole gets no countersink. A hole is only opened there if it is
open all around at that depth, so a slanted far side needs a greater depth. The size of a finished thread cannot be
changed; scaling one also scales its pitch.

Chamfers and Roundings (`cadget-core::rounding`, Commands `chamfer_edges` and `round_edges`): the Faces beside each
Edge are cut back and strips of flat Faces go between; the ends are calculated corner by corner, so vertices are exact
and Faces keep their ids. Where outer and inner Edges meet in a corner of three, the odd one is done first and the
others then run around it. If strips swallow each other at a corner, such as the short last piece of arc beside the
flat side of a shaft, cutters are taken off with booleans instead (`rounding/cutters.rs`), but only if every other
Face and corner survives. Where a run ends at a flat wall, straight or slanted, such as the rim of a rod partly sunk
into a block, the strips run on into the wall (`rounding/walls.rs`): if the last piece of arc is shorter than the size
needs, those of the pieces before it do so in its place, line by line. At a slanted wall, pieces of the round side that
lie wholly between the Edge and the wall then vanish, and where the round side comes out of the wall below its rim, the
strips follow it. Every result is checked for being Manifold. A Rounding is within 0.01 mm of the true shape
like a circle, the piece of a sphere at a corner within about 0.02 mm. Agents name Edges by points on them or by Faces.

Measured in a release build: all Edges of a box with 4 mm 1 ms, the rim of a cylinder of 100 mm 12 ms; with cutters
60 ms for a shaft of 10 mm and 1 s for one of 100 mm. A rim that ends at a wall takes 1 ms.

Known limits of Chamfers and Roundings: refused are an outer and an inner Edge that meet without the third Edge
there, corners of more than three Faces where only some Edges are picked (unless it bulges everywhere), corners of five
and more Faces that no ball touches at once, and any size at which a Face vanishes, such as a radius of half the
thickness. At a short last piece of arc the wall must be flat, and the Edges of the wall itself not picked along with the
run: then sizes larger than the piece are often refused. Where a straight wall hides the rest of a round rim, the strips
go straight on from the last piece that shows, not along the hidden arc. The mitre that a Rounding leaves
sharp at an upright Edge takes only small sizes later, because the strips beside it are narrow.

Updates: `cadget-app/src/updates.rs` asks, downloads and checks, with the network and the system behind
a trait so that tests need neither; `src/app/updates.rs` shows it. HTTPS comes from `ureq` and `rustls`, the
certificates from the system. Known limits: the installers are not signed; other open Cadget windows are not closed.

Hotkeys: one table (`cadget-app/src/hotkeys.rs`) lists every action with its id, name, group and
default keys; `CadgetApp::act` (`src/app/keys.rs`) says what each does, for its key and its menu
entry. Hints name keys by action (`{move}`), so they follow every change. `hotkeys.json` maps ids to
a key such as `"Ctrl+Shift+S"`, a list of keys, or `null` for none, and holds only what differs from the defaults. If
two of its entries name one key, the action listed first in the window keeps it; a key in the file
wins over a default the file does not mention. Conflicts, unknown ids and unreadable entries are told in the
status bar at startup and in the window; unknown ids and unreadable entries stay in the file. A file
that is no JSON leaves all defaults, and is copied aside before the window writes a new one. In the
window, a taken key is moved only after asking, and the other action then has none; one action or
all can be reset. While an operation runs, digits and `,` `.` `;` `-` belong to its value, and once
a value has begun `m`, `c`, `i`, `n`, `"` and Space do too, whatever action has that key. The views, Zoom
to all, Drop and Delete wait until no operation is in progress. Only Undo and Redo repeat while held.

New and recent files: New replaces the session as Open does, so a connected agent goes on in the new
project; an import that is still reading its file arrives there, and a Repair or Separate that is
running is dropped.
While a file dialog is open, New and Open recent wait for the user to close it. The list
(`cadget-app/src/recent.rs`) is in `recent.json` in the config directory, a list of paths, not in
`settings.json`: it is read again before each change and when the menu opens, so several running
Cadgets share it. A project gets into it once the window has its file, however that came about: File →
Open, the command line, Save, or an agent's `save`. One file by two paths, such as a link, is one entry,
under the path used last. A file that is gone leaves the list when it is chosen; if its folder is gone
too, as with a drive that is not connected, it stays.

Known limits of recent files: a path that is not valid Unicode is not remembered; two Cadgets that save
in the same instant can lose one entry; no keys for the entries.

Known limits of hotkeys: signs such as `/` or `?` do not tell apart whether Shift is held, as that
depends on the layout; the pages in the Help menu, the licenses and the entries of the Agent menu are not in the table.

The MVP is complete, and so is the first version of the HTML documentation.

Documentation site (`docs/site`, built by `cadget-docs`): Get started; tours (long nut with a thread, which the start page plays, box with a lid,
bracket with holes, hollow body cut and joined with pins); tools with an overview of the hotkeys;
concepts (Bodies stay separate, Manifold, Groups, precision); agents (MCP setup, command reference
from the schemas). In a tour the text scrolls beside a stage that looks like the app: its toolbar
(icons, names and keys come from `cadget_render::TOOLS`, which the app uses too), the measurement
box and a model that can be turned (three.js, bundled, no CDN). Each step is a list of moves
(tool, button, key, click, typed value) that the stage plays with a cursor, or, with "Try it yourself",
waits for the reader to do. The Commands behind them run through the core at build time, and Faces
a move made or changed are highlighted. Pages follow the light and dark themes and need no server.
Every page, tour and list of releases is there in English and, below `de/`, in German; a switch at the top right leads
to the same page in the other language. English is the default and nothing redirects by the browser's language. Names of
tools, menus and buttons in the German pages come from the German texts of the app; the descriptions of the agent
tools and the pictures are English in both. A German tour takes its moves from the English one. Done: the
builder, the viewer, the start page, the four tours, Get started, tools and keys, concepts, agents (both ways to connect,
an example whose commands run at build time, all agent tools from their schemas).

Cut (`cut` Command, `cadget-core::section`): divides Bodies along a plane into two, as one undo
step; without ids all visible Bodies. The cut is made triangle by triangle, not with the boolean
kernel, so open Bodies can be cut as well; vertices within the merge tolerance count as on the
plane, so planes along an existing Face leave no thin walls. Each side is one Body, even if it
falls into separate pieces. In the window, Cut is a button of the Section tool.

Section view: tool `X` opens the selected Bodies; without any it waits for a click on one. `Ctrl` + click adds
more, `Shift` + click takes one away, `Esc` lets go of all. Everything else stays whole, in the view and in a Cut
(`cadget-core::section::SectionView`). The plane starts parallel to the ground at half their height. A
click grips the plane, it follows the mouse along its normal (snapping to visible points) and a
second click leaves it there; a typed distance works too, `Esc` puts it back. An `Alt` tap
switches to tilting about the point gripped (arrows pick the axis, degrees can be typed). When
moving, an arrow key sets the plane across that axis through that middle. The card
under the toolbar has Move/Tilt/Pins, Flip (show the other side), Cut, Keep open and Close. Above the measurement box X, Y and Z show
which axis the plane lies across, or tilts about; a click picks another. The view hides
those Bodies on the side the normal points to and fills cut material with its own colour;
grid and guides stay whole. It changes no Body and ends without a cut when another tool is taken up, like with Close. With Keep open it
stays on with other tools; `X` then returns to
the Section tool, and `X` there (or the View menu) turns it off; the label top left tells that it is on. Picking,
snapping and rectangle selection only see what is shown; a click on cut material selects its
Body. Where Bodies overlap, the one with the least volume (the inner one) is shown and picked. Cut splits what the section opens, in one undo step, then ends
the section view and selects the parts. An open Body has no inside: it is hidden on one side but
not filled, and its cut stays open. Agents pass `section` to `render_view`, which opens all Bodies and hides Sketch Faces and loose Edges too.

While the plane stands still, the outline of cut material offers endpoints, midpoints, centers and
Edges to snap to like any Face, e.g. to measure walls with the tape (`cadget-core::pins`,
`CutMaterial`); a cut Mesh Body only its Edges.

Pins: loose dowels that join the parts of a cut after printing (separate, so both cut Faces stay
flat and print without supports). In the Section tool's Pins mode a click on cut material sets one,
a click on it takes it away; a place where it does not fit shows red, with the reason in the
status bar. It needs 0.4 mm of wall around and below its hole and between holes. Defaults: Ø 5 mm,
8 mm deep in each part, holes 0.2 mm wider and at each end 0.2 mm deeper; the sizes are remembered
in the settings. Pins stay set while the plane moves along or tilts, and are checked again there. Cut
(`pins` in the `cut` Command) drills both parts and lays the pins with chamfered ends on the ground
beside the model, all in one undo step.

Templates: `cadget-core::outline` has the outlines that come with Cadget (sizes, checks, corners), drawn by
the `draw_outline` Command. `cadget_core::template_of` takes entities out of a scene and lays them down (the
middle of the underside at the origin, a flat drawing with its front up); the `place_template`
Command puts that into a scene. It carries the content, so the core reads no files: the app and
`cadget-agent` fill it in by name from `cadget_io::TemplateFolder`. The app reads the folder and paints
the pictures on another thread (`cadget-app/src/templates.rs`).

Known limits of templates: loose Edges in a template do not divide a Face; the preview of a template
with a very large mesh is transformed every frame and may stutter; an outline drawn into a Face cannot be turned
or resized afterwards, only undone.

Known limits of the section view: a Body part
that starts exactly at the plane on the hidden side still shows the outline of its Face there.

Known limits of the touchpad: pulling apart and turning need Wayland or, on Windows, a precision touchpad. On X11 only
`Ctrl` + two fingers zooms and `Shift` + two fingers turns; on Windows with another touchpad, turning is missing and
pulling apart zooms in steps, if its driver makes a wheel with `Ctrl` out of it. While
the switch is on, the wheel of a mouse shifts the view instead of zooming.

Known limits of the look: egui's built-in fonts (no Inter yet); where the windowing system
does not report the desktop theme (Wayland), it is read once at start from the desktop portal,
so a later switch of the desktop theme shows after a restart; hidden soft edges are decided
by angle only, so a deliberately drawn edge between Faces bent by less than 30° is hidden too.

Known limits of drawing: Edges stay separate from Body Faces, so a Line along an existing Body
edge remains a loose Edge on top of it (this lets loops beside a Body close into Faces); parts
of a shape outside a Body Face stay loose Edges; Faces split by Lines keep collinear vertices.
A notch pushed deeper than the wall below its edge (beside a step) is cut without that
overreach, so on a turned Body it can still leave a wall of no thickness there.

Known limits of placing: a Face laid down lies on the plane even where other parts of a concave
Body reach below it; nothing moves sideways, so a Body put onto another Body's Face can land on
that Face's plane beside the Face.

Known limits of import and repair: a part that lies completely within the solid of another is not
reported, as no surface passes through another; a single Face that overlaps itself is only found by
the Faces around it; a surface that passes through itself is not repaired; one repair spends about
a minute on uniting parts at most and leaves the rest marked; an export waits for the check of
a large mesh if it is still running; filling a hole of 100 000 edges takes about 20 s; a wall that two touching parts share, where each should have its own, counts as a wall
inside the solid, and repair joins the parts; a hole whose boundary overlaps itself seen from the
front is only filled up to 256 edges; a hole stays open if its fill would run into another part of
the Body; Separate puts open pieces, and holes that stick out, outside of all closed parts together
into one last Body;
a boolean with a Mesh Body as tool
leaves its triangles as small Faces of an Editable target.

Known limits of large meshes: changes made in the window (Move, Push/Pull, Boolean, …; not Repair
and Separate) still
run on the UI thread, about 0.1 s for a committed Move of a million triangles, longer for a
boolean; building the render geometry and uploading it (about 0.02 s) happens there too. If
the session changes while an import or agent tool works on its copy, the work is redone under
the lock, which stalls the window once.

Known limits of groups: Sketch Faces, loose Edges and guides stay at the top level and cannot be
selected while a Group is open; Groups only organize and select, they have no own transform.

Known limits of guides: guide lines are drawn 20 view distances either way from the point
nearest the view centre; a rectangle selection never catches guide lines (click them);
Inference finds where guide lines cross Edges and each other, not where Edges cross Edges.

What is visible (`cadget-core::sight`) is found by lines of sight from the few points near the cursor
to the eye, through the same BVH as picking. A point within a pixel of the outline of what hides it
counts as visible.

Known limits of inference: Sketch Faces hide nothing; where thousands of hidden points lie
within the capture radius (a large model far away), it gives up after 3000 lines of sight, and a
visible point farther from the cursor may be missed; rectangle selection still
catches what is hidden; rectangles get no axis inferences through their first corner; axis lock applies to the
circle radius, push/pull, Move and Line. Circle centers are recognized from
the polygon (8+ vertices at one radius); storing Curves (centre, radius) would make this exact.
