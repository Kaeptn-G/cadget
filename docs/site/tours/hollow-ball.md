# A hollow ball in two halves

A closed hollow shape is hard to print: supports inside would never come out again. So you look
inside, hollow the ball, cut it in two and join the halves with pins after printing.

## Put a ball in a ball

Both spheres sit at the origin, so the second one disappears inside the first. The space between
them becomes the wall, 9 mm thick, which leaves room for the pins.

```cadget
{ "play": [
  { "tool": "sphere" },
  { "key": "O", "say": "Put the center at the origin", "snap": "Origin" },
  { "type": "30", "run": { "command": "draw_sphere", "center": [0, 0, 0], "radius": 30 } },
  { "key": "O", "say": "Use the same center again", "snap": "Origin" },
  { "type": "21", "run": { "command": "draw_sphere", "center": [0, 0, 0], "radius": 21 } }
] }
```

## Look inside and hollow it

You cannot click what you cannot see. The section view opens the body you select: it hides the upper
half of the outer ball, and you can reach the inner one. Another tool would end the view, so click
Keep open first. Subtract takes the second body you click away from the first.

```cadget
{ "play": [
  { "click": [12.559, -12.887, 23.987], "say": "Click the outer ball" },
  { "tool": "section", "section": { "point": [0, 0, 0], "normal": [0, 0, 1], "bodies": ["body@12.559,-12.887,23.987"] } },
  { "button": "Keep open" },
  { "tool": "boolean" },
  { "click": [18, -18, 0], "say": "Click the outer ball near its rim" },
  { "click": [8.791, -9.021, 16.791], "say": "Click the inner ball",
    "run": { "command": "boolean", "op": "subtract", "target": "body@18,-18,0", "tool": "body@8.791,-9.021,16.791" } }
] }
```

## Cut it in two, with pins

So far the section only shows the inside. Cut really divides the ball along this plane. Before
that, set two pins in the wall: Cadget makes the holes in both halves, a little wider than the
pins, and refuses a place where the wall would get too thin.

```cadget
{ "play": [
  { "tool": "section" },
  { "button": "Pins" },
  { "click": [25, 0, 0], "say": "Click the middle of the wall on the right", "pin": true },
  { "click": [-25, 0, 0], "say": "Click the middle of the wall on the left", "pin": true },
  { "button": "Cut", "run": { "command": "cut", "point": [0, 0, 0], "normal": [0, 0, 1],
    "pins": { "at": [[25, 0, 0], [-25, 0, 0]], "diameter": 5, "depth": 8, "clearance": 0.2 } } }
], "keep_section": true }
```

## Take the halves apart

The ball looks whole again, but it is two bodies now, and the pins lie beside it. Click the upper
half so that only this one is selected. Three values with semicolons move it along the red, green
and blue axis.

```cadget
{ "play": [
  { "click": [12.559, -12.887, 23.987], "say": "Click the upper half" },
  { "tool": "move" },
  { "type": "-70;0;0", "run": { "command": "move", "ids": ["body@12.559,-12.887,23.987"], "offset": [-70, 0, 0] } }
] }
```

## Turn the lower half over

The upper half already lies flat on the ground. The other one stands on its round side, below the
ground. Lay flat puts its cut face down.

```cadget
{ "play": [
  { "tool": "lay flat" },
  { "click": [18, -18, 0], "say": "Click the cut face of the lower half",
    "run": { "command": "place_on_plane", "ids": ["body@18,-18,0"], "face": "face@18,-18,0" } }
] }
```

## Export for the printer

Both halves lie on their flat sides and grow narrower towards the top, so they need no supports
outside. Inside, the top of the dome may sag a little, where nobody sees it.

After printing, put the pins into one half and press the other one on. If they are loose, add a
drop of glue.

```cadget
{ "play": [
  { "key": "Ctrl+E", "say": "Export the file for your slicer" }
] }
```
