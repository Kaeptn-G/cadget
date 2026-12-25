# A bracket with screw holes

An angle that holds a shelf, with holes exactly where you want them and ribs that keep it from
bending. You mark places with guides, copy a part and join bodies into one.

## Draw the base

Two values with a semicolon between them: the width along the red axis, then the depth along the
green one.

```cadget
{ "play": [
  { "tool": "rectangle" },
  { "key": "O", "say": "Put the corner at the origin", "snap": "Origin" },
  { "type": "60;40", "run": { "command": "draw_rectangle", "corner": [0, 0, 0], "width": 60, "depth": 40 } },
  { "tool": "select" },
  { "click": [30, 20, 0], "say": "Click the rectangle" },
  { "tool": "push/pull" },
  { "type": "4", "run": { "command": "push_pull", "face": "face@30,20,0", "distance": 4 } }
] }
```

## Raise the wall

Start at the back corner. The minus sign makes the rectangle grow towards you instead of away from
the plate. It splits the top into two faces, and you pull up only the narrow one.

```cadget
{ "play": [
  { "tool": "rectangle" },
  { "click": [0, 40, 4], "say": "Click the back left corner of the top", "snap": "Endpoint" },
  { "type": "60;-4", "run": { "command": "draw_rectangle", "corner": [0, 40, 4], "width": 60, "depth": -4 } },
  { "tool": "select" },
  { "click": [30, 38, 4], "say": "Click the narrow strip" },
  { "tool": "push/pull" },
  { "type": "36", "run": { "command": "push_pull", "face": "face@30,38,4", "distance": 36 } }
] }
```

## Mark the places for the holes

The tape measure makes guides: dashed lines that help you draw and are never printed. Click an
edge, move the mouse over the plate so the guide follows, and type how far it should be from the
edge.

```cadget
{ "play": [
  { "tool": "tape measure" },
  { "click": [0, 22, 4], "say": "Click the left edge, then move right", "snap": "On Edge" },
  { "type": "12", "run": { "command": "add_guide", "point": [12, 22, 4], "direction": [0, 1, 0] } },
  { "click": [60, 22, 4], "say": "Click the right edge, then move left", "snap": "On Edge" },
  { "type": "12", "run": { "command": "add_guide", "point": [48, 22, 4], "direction": [0, 1, 0] } },
  { "click": [22, 0, 4], "say": "Click the front edge, then move back", "snap": "On Edge" },
  { "type": "14", "run": { "command": "add_guide", "point": [22, 14, 4], "direction": [1, 0, 0] } }
] }
```

## Drill two holes

Where two guides cross, the circle snaps to the crossing. A radius of 2.25 gives a hole 4.5 mm wide,
which leaves an M4 screw some room. Pushed in as deep as the plate is thick, the circle becomes a hole.
Push/pull stays in your hand, so for the second hole a click on the circle is enough.

```cadget
{ "play": [
  { "tool": "circle" },
  { "click": [12, 14, 4], "say": "Click the left crossing", "snap": "Intersection" },
  { "type": "2.25", "run": { "command": "draw_circle", "center": [12, 14, 4], "radius": 2.25 } },
  { "click": [48, 14, 4], "say": "Click the right crossing", "snap": "Intersection" },
  { "type": "2.25", "run": { "command": "draw_circle", "center": [48, 14, 4], "radius": 2.25 } },
  { "tool": "select" },
  { "click": [12, 14, 4], "say": "Click the left circle" },
  { "tool": "push/pull" },
  { "type": "-4", "run": { "command": "push_pull", "face": "face@12,14,4", "distance": -4 } },
  { "click": [48, 14, 4], "say": "Click the right circle" },
  { "type": "-4", "run": { "command": "push_pull", "face": "face@48,14,4", "distance": -4 } }
] }
```

## One more in the wall

Guides can be points too. Click the middle of the top edge, lock the blue axis with the arrow key
and type how far to go: minus means down. Drawing works the same on a standing face.

```cadget
{ "play": [
  { "tool": "tape measure" },
  { "click": [30, 36, 40], "say": "Click the middle of the wall’s front top edge", "snap": "Midpoint" },
  { "key": "↑", "say": "Lock the blue axis" },
  { "type": "-14", "run": { "command": "add_guide", "point": [30, 36, 26] } },
  { "tool": "circle" },
  { "click": [30, 36, 26], "say": "Click the guide point", "snap": "Guide Point" },
  { "type": "2.25", "run": { "command": "draw_circle", "center": [30, 36, 26], "radius": 2.25, "normal": [0, -1, 0] } },
  { "tool": "select" },
  { "click": [30, 36, 26], "say": "Click the circle" },
  { "tool": "push/pull" },
  { "type": "-4", "run": { "command": "push_pull", "face": "face@30,36,26", "distance": -4 } }
] }
```

## Add a rib

Load on the plate would bend the corner open. A rib stops that. Draw a triangle from corner to
corner; when the last line comes back to the start, it becomes a face you can pull.

```cadget
{ "play": [
  { "tool": "line" },
  { "click": [0, 0, 4], "say": "Click the front left corner of the plate", "snap": "Endpoint" },
  { "click": [0, 36, 4], "say": "Click the corner where plate and wall meet", "snap": "Endpoint",
    "run": { "command": "draw_line", "points": [[0, 0, 4], [0, 36, 4]] } },
  { "click": [0, 36, 40], "say": "Click the top of the wall", "snap": "Endpoint",
    "run": { "command": "draw_line", "points": [[0, 36, 4], [0, 36, 40]] } },
  { "click": [0, 0, 4], "say": "Click the first corner again", "snap": "Endpoint",
    "run": { "command": "draw_line", "points": [[0, 36, 40], [0, 0, 4]] } },
  { "tool": "select" },
  { "click": [0, 26, 16], "say": "Click the triangle" },
  { "tool": "push/pull" },
  { "type": "4", "run": { "command": "push_pull", "face": "face@0,26,16", "distance": 4 } }
] }
```

## Copy it to the other side

You need the same rib on the right. Copy and paste it: the copy hangs on the cursor until you click
or type how far it is from the original. The plate is 60 mm wide and the rib 4 mm, so that is 56 mm
along the red axis and nothing along the other two.

```cadget
{ "play": [
  { "click": [4, 26, 16], "say": "Click the rib" },
  { "key": "Ctrl+C", "say": "Copy it" },
  { "key": "Ctrl+V", "say": "Paste the copy" },
  { "type": "56;0;0",
    "run": { "command": "move", "ids": ["body@4,26,16"], "offset": [56, 0, 0], "copy": true } }
] }
```

## Make it one part

The ribs touch the bracket, but they are still bodies of their own. Boolean joins them: select all
three, choose union, then click the base, the body the others are added to. In the app <kbd>B</kbd>
switches between union, subtract and intersect too.

```cadget
{ "play": [
  { "click": [30, 5, 4], "say": "Click the plate" },
  { "click": [4, 26, 16], "say": "Hold Ctrl and click the left rib", "ctrl": true },
  { "click": [60, 26, 16], "say": "Hold Ctrl and click the right rib", "ctrl": true },
  { "tool": "boolean" },
  { "button": "Union" },
  { "click": [30, 5, 4], "say": "Click the plate: it is the base",
    "run": { "command": "boolean", "op": "union", "target": "body@30,5,4", "tool": "body@4,26,16", "also": ["body@60,26,16"] } }
] }
```

## Export for the printer

The bracket prints as it stands: the plate lies flat and the ribs need no supports. The guides are
not part of the file.

To change it later, also save the project with <kbd>Ctrl</kbd>+<kbd>S</kbd>.

```cadget
{ "play": [
  { "key": "Ctrl+E", "say": "Export the file for your slicer" }
] }
```
