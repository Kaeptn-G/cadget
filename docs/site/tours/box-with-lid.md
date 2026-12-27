# A round box with a lid

Two parts that fit together, from an empty window to the file for the printer. Watch each step,
or do it yourself: the tools on this page work like the ones in the app.

## Draw a circle

You never need to hit a size with the mouse. Whenever a tool waits for one, just type it. Here it
is the radius, in millimetres.

```cadget
{ "play": [
  { "tool": "circle" },
  { "key": "O", "say": "Put the center at the origin", "snap": "Origin" },
  { "type": "30", "run": { "command": "draw_circle", "center": [0, 0, 0], "radius": 30 } }
] }
```

## Pull it up

This is how most things work: click what you mean, then press the key of what to do with it. The
flat shape becomes a solid, 40 mm high. Cadget calls it a *body*.

```cadget
{ "play": [
  { "click": [0, 0, 0], "say": "Click the circle" },
  { "tool": "push/pull" },
  { "type": "40", "run": { "command": "push_pull", "face": "face@0,0,0", "distance": 40 } }
] }
```

## Draw the opening

Move over the rim and the app shows its center, so you can click it exactly. The new circle leaves
a ring 2 mm wide: the wall of the box.

```cadget
{ "play": [
  { "tool": "circle" },
  { "click": [0, 0, 40], "say": "Click the center of the top", "snap": "Center" },
  { "type": "28", "run": { "command": "draw_circle", "center": [0, 0, 40], "radius": 28 } }
] }
```

## Push it in

The click selects the whole box, and push/pull takes the face under the cursor, so leave the mouse
where it is. A minus sign pushes into the body instead of pulling out of it. The body is 40 mm high, so 2 mm
are left for the floor.

```cadget
{ "play": [
  { "click": [0, 0, 40], "say": "Click the disc" },
  { "tool": "push/pull" },
  { "type": "-38", "run": { "command": "push_pull", "face": "face@0,0,40", "distance": -38 } }
] }
```

## Start the lid beside it

Turn the mouse wheel to zoom out if there is no room beside the box. Where exactly you put the lid
does not matter, as long as it is on the red axis.

This plate is a body of its own. Bodies stay separate even when they touch, until you join them
yourself.

```cadget
{ "play": [
  { "tool": "circle" },
  { "click": [75, 0, 0], "say": "Click the red axis, right of the box", "snap": "On red axis" },
  { "type": "30", "run": { "command": "draw_circle", "center": [75, 0, 0], "radius": 30 } },
  { "tool": "select" },
  { "click": [75, 0, 0], "say": "Click the new circle" },
  { "tool": "push/pull" },
  { "type": "3", "run": { "command": "push_pull", "face": "face@75,0,0", "distance": 3 } }
] }
```

## Add a lip that fits

The lip reaches into the box and holds the lid. Why 27.8 and not 28? Printed walls come out a
little thicker than drawn. A gap of 0.2 mm all around lets the lid slide in. If it is too tight or
too loose on your printer, change this number.

```cadget
{ "play": [
  { "tool": "circle" },
  { "click": [75, 0, 3], "say": "Click the center of the plate", "snap": "Center" },
  { "type": "27.8", "run": { "command": "draw_circle", "center": [75, 0, 3], "radius": 27.8 } },
  { "tool": "select" },
  { "click": [75, 0, 3], "say": "Click the disc" },
  { "tool": "push/pull" },
  { "type": "5", "run": { "command": "push_pull", "face": "face@75,0,3", "distance": 5 } }
] }
```

## Hollow the lip

A solid lip only costs filament. What remains is a ring 2 mm wide on a plate 3 mm thick.

```cadget
{ "play": [
  { "tool": "circle" },
  { "click": [75, 0, 8], "say": "Click the center of the lip", "snap": "Center" },
  { "type": "25.8", "run": { "command": "draw_circle", "center": [75, 0, 8], "radius": 25.8 } },
  { "tool": "select" },
  { "click": [75, 0, 8], "say": "Click the disc" },
  { "tool": "push/pull" },
  { "type": "-5", "run": { "command": "push_pull", "face": "face@75,0,8", "distance": -5 } }
] }
```

## Turn the lid over

Will it fit? Try it before you print. Lay flat takes the face that should rest on something, then
the face it should rest on. The lid turns over by itself, and the two faces lie at the same height.

```cadget
{ "play": [
  { "tool": "lay flat" },
  { "click": [95.4, -20.4, 3], "say": "Click the narrow ring around the lip" },
  { "click": [20.5, -20.5, 40], "say": "Click the rim of the box",
    "run": { "command": "place_on_plane", "ids": ["body@95.4,-20.4,3"], "face": "face@95.4,-20.4,3", "onto": "face@20.5,-20.5,40" } }
] }
```

## Put it on the box

Once you press the key, the lid hangs on the cursor, held at the middle of its underside. The arrow
key keeps it on the red axis, so it cannot slip up, down or sideways. Move over the rim of the box to
find its center.

```cadget
{ "play": [
  { "click": [75, 0, 43], "say": "Click the lid" },
  { "tool": "move" },
  { "key": "→", "say": "Lock the red axis" },
  { "click": [0, 0, 40], "say": "Click the center of the box", "snap": "Center",
    "run": { "command": "move", "ids": ["body@75,0,43"], "offset": [-75, 0, 0] } }
] }
```

## Look inside

The section view hides one side of what you select and colours the material the plane passes through.
Everything else stays whole, so add the box with <kbd>Ctrl</kbd> + click. You can see the lip inside the wall, with the gap between them.

Nothing has been cut: press <kbd>X</kbd> again and the box is whole.

```cadget
{ "play": [
  { "click": [0, 0, 43], "say": "Click the lid" },
  { "tool": "section", "section": { "point": [0, 0, 39], "normal": [0, 0, 1], "bodies": ["body@0,0,43"] } },
  { "click": [21.208, -21.208, 20], "ctrl": true, "say": "Hold Ctrl and click the box",
    "section": { "point": [0, 0, 39], "normal": [0, 0, 1], "bodies": ["body@0,0,43", "body@21.208,-21.208,20"] } },
  { "key": "←", "say": "Cut across the green axis", "section": { "point": [0, 0, 0], "normal": [0, -1, 0] } }
] }
```

## Export for the printer

Both parts print best the way you made them, flat on the ground and without supports. So take back
the move and the turn, then export a 3MF file and open it in your slicer.

To change the box later, also save the project with <kbd>Ctrl</kbd>+<kbd>S</kbd>.

```cadget
{ "play": [
  { "key": "Ctrl+Z", "say": "Take back the move", "undo": 1 },
  { "key": "Ctrl+Z", "say": "Take back the turn", "undo": 1 },
  { "key": "Ctrl+E", "say": "Export the file for your slicer" }
] }
```
