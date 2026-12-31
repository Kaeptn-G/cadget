# What's new

## 0.1.11 - 2026-12-31

### New

- **Colors.** Press `I`, choose a color and click a face. `Shift` + click colors the whole body, `Alt` + click takes
  up a color that is there. The dot beside a body or group in the outliner colors it too. A 3MF file keeps the colors,
  and your slicer asks which filament to use for each. STL files have no colors. Agents have `set_color` for it.
- **Boolean keeps the colors.** If the bodies have different ones, the card also offers to give the whole result the
  color of one of them.
- **Import 3MF files.** File → Import and dragging into the window now take 3MF files as well as STL. Objects, parts,
  names, places and colors come along, also the filament colors of a slicer. What the slicer would cut away is cut away.
  If you painted with a fine brush, a triangle gets its main color. Agents have `import_3mf` for it.
- **Touchpad.** Switch on Touchpad at the bottom right, and you need no mouse: two fingers shift the view, pulled apart
  they zoom, turned around each other they turn it. With `Shift` they turn and tilt it. Without the switch everything
  stays as it was.
- **Quit from the menu.** File → Quit or `Ctrl+Q` closes Cadget, also where windows have no buttons. If there are unsaved
  changes, it asks first.

## 0.1.10 - 2026-12-28

### New

- **Rotate one face.** Press `Q` twice, or `Q` and Face, click a point on a face and move the mouse or type degrees: a
  wall leans, a box becomes a wedge, a cylinder gets a slanted top. The faces around it follow; one that cannot stay
  flat gets folds. The arrow keys pick the axis. Agents have `rotate_face` for it.

### Fixed

- A distance you type while moving works again after moving the mouse only a tiny bit. Zoomed in far, Cadget asked to
  move the mouse first.
- What you move onto the cut of a section view that is kept open lands exactly on it.
- Cadget looks for a new version when you first start it on a day. Before, 24 hours had to pass, so after a late evening
  it did not look the next morning.
- Finding a command by what you want to do, such as “bevel”, now offers the matching option first, here Chamfer. Before,
  you could get the tool as you used it last.

## 0.1.9 - 2026-12-28

### New

- **Find a command.** Press `Ctrl+F` and type a part of a name, or what you want to do, such as “hole” or
  “measure”. It finds tools, menu entries, options and templates, and shows their keys. What you are in the middle of
  waits meanwhile.

### Better

- **The section view opens only what you select**, and cuts only that; everything else stays whole. If nothing is
  selected, it asks for a body first. `Ctrl` + click adds more.
- **See the axis of a section.** X, Y and Z at the bottom right show which axis the plane is bound to. Click another
  one to change it.
- **Another tool ends the section view**, without cutting anything. To work inside a body, click Keep open first.
- **The window no longer gets too narrow for the tools.** Long file names are shortened, too.
- **An import no longer reaches into a project you open meanwhile.** In rare cases Cadget still asked there about its
  parts.
- **Round edges that end at a wall can be chamfered and rounded in any size that fits**, such as the rim of a cylinder
  partly sunk into a block. Before, this was often refused as too large, even for small sizes.
- **Moving by mouse goes in steps of 0.1 mm or more**, so nothing ends up out of line by less than you can see. Points,
  edges and faces it snaps to are still met exactly. For finer steps, type the distance.

## 0.1.8 - 2026-12-27

### New

- **Chamfers and rounded edges.** The new tool Edges (`U`) cuts edges off flat or makes them round, by a size you
  type. Click single edges, a face for all around it, or `Ctrl` + click for the whole body; the rim of a hole is one
  click. Edges between a wall and a floor gain material instead. AI agents can use it.

### Better

- **Tap `Alt` to switch what a tool does**, such as copy or original, rod or hole, chamfer or rounding. This was
  `Ctrl` before, which got in the way of `Ctrl` + click. Held down, `Alt` still turns snapping off.
- **The installer for Windows no longer needs an administrator.** Choose “Only for me” or “For all users of this
  computer”. If you already have Cadget, it stays installed for all users, and updates still ask for an
  administrator. To change that, uninstall Cadget first and then install the new version.

## 0.1.7 - 2026-12-27

### New

- **Cadget speaks German**, and so does its website. The program follows the language of your system;
  View → Language picks another. On the website you switch at the top right.
- **New project and recent files.** `Ctrl+N` starts an empty project, and File → Open recent lists the
  last ten you had open. Cadget asks before unsaved changes are lost.
- **Updates from within Cadget.** If you say yes on the first start, Cadget looks once a day for a new
  version. Help → Check for updates… does it at any time. The installer for Windows and the packages for
  Ubuntu and Debian are downloaded, checked and opened for you.
- **Templates.** The new tool `E` brings outlines for nuts, slots, cases, keyholes, motor shafts and holes
  without supports. Click the middle on a face, type the size, then push or pull. Edit → Save as template…
  keeps what is selected for all your projects. AI agents can use both.
- **Screw threads.** The new tool Thread (`H`) makes threaded rods and threaded holes, M3 to M20 or any size
  you like. Holes get a little room, so that a printed or a bought screw turns in them. AI agents can use it.
- **A new tour to start with:** a long nut with a thread, in five steps. Do it on the website, without
  installing anything.

### Better

- **Turn the connection for AI agents off and on** with Agent → Let agents connect. Cadget remembers it.
- **The installer for Windows finds the Cadget you have.** An update goes into the same folder, also if you
  chose one of your own.
- **Repair finds surfaces that pass through themselves**, such as parts in one STL file that overlap.
  Overlapping parts are joined into one. What is not clear is marked red, as before, and the export warns
  about it.

### Fixed

- Push/pull no longer fails on a face where three lines nearly meet in one point. Exported files had a
  gap without width at such places.
- An STL file that is still being imported no longer ends up in another project you open meanwhile.
- Opening a project closes what was still open for the old one, such as an export warning.
- A sphere drawn while a group is open goes into that group.

## 0.1.6 - 2026-12-25

The first update after 0.1.5.

### New

- **Export for your slicer as 3MF.** `Ctrl+E` now offers 3MF and STL. A 3MF file keeps the names and the
  size, and a group arrives as one object with a part for each body.
- **Your own hotkeys.** Edit → Hotkeys… lists everything that can have a key, and lets you change it.
- **Copy and paste.** `Ctrl+C` and `Ctrl+V` hang a copy on the cursor; click where it goes, or type how
  far.
- **Separate into parts.** If an STL file holds several parts, Cadget asks whether to make a body of
  each. Later you find it in the Edit menu and in the outliner.
- **For AI agents:** the tools `export_3mf` and `separate`, and `boolean` takes several bodies at once.

### Better

- **Tools start on what is selected.** Select first, then press the key of Move, Rotate, Scale or
  Push/Pull, and move the mouse or type a size. Boolean works with more than two bodies.
- **Repair does much more.** It handles parts that touch, stray and missing sides, and holes of any size.
  What it cannot mend without guessing it marks red and shows you.
- **Snapping keeps to what you see.** The cursor no longer jumps to edges hidden behind a body. Press `V`
  to see through all bodies and reach them again.
- **Nothing is lost by accident.** Cadget asks before it closes or opens another project while changes are
  not saved, and a full disk no longer destroys the file you had.

### Fixed

- A broken project file is refused with a reason instead of crashing Cadget later.
- Previews follow when an agent changes the model below them.
- Hollow parts stay hollow when you import them.

There is no version for Macs any more until someone can test it there; the last one is 0.1.5.
