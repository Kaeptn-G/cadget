# A long nut with a thread

A nut that joins two M10 threaded rods. You start with a ready-made shape, pull it up and cut a thread
into it. Watch each step, or do it yourself: the tools on this page work like the ones in the app.

## Start with a hexagon

Templates are shapes you need often. For the hexagon you type how far apart two opposite sides are, in
millimetres: 17 fits a 17 mm wrench, a common size for M10.

You never need to hit a size with the mouse. Whenever a tool waits for one, just type it.

```cadget
{ "play": [
  { "tool": "templates" },
  { "button": "Hexagon" },
  { "key": "O", "say": "Put the middle at the origin", "snap": "Origin" },
  { "type": "17", "run": { "command": "draw_outline", "outline": { "shape": "hexagon", "across_flats": 17 }, "center": [0, 0, 0] } }
] }
```

## Pull it up

This is how most things work: click what you mean, then press the key of what to do with it. The
flat shape becomes a solid, 30 mm high. Cadget calls it a *body*.

```cadget
{ "play": [
  { "click": [0, 0, 0], "say": "Click the hexagon" },
  { "tool": "push/pull" },
  { "type": "30", "run": { "command": "push_pull", "face": "face@0,0,0", "distance": 30 } }
] }
```

## Cut the thread

The Thread tool makes threaded rods and threaded holes. In the app you pick the size on the card below the
tools; it starts with M10. You only say where the hole begins and how deep it goes: 30 mm is all the way through.

Cadget makes the hole 0.3 mm wider than the screw, so that a printed or a bought one turns in it.

```cadget
{ "play": [
  { "tool": "thread" },
  { "button": "Hole" },
  { "click": [0, 0, 30], "say": "Click the middle of the top", "snap": "On blue axis" },
  { "type": "30", "run": { "command": "thread", "center": [0, 0, 30], "diameter": 10, "pitch": 1.5, "length": 30, "hole_in": "body@0,0,30", "clearance": 0.3 } }
] }
```

## Look inside

Select the nut first. The section view hides one side of it, so you see the thread from top to bottom. It starts level with
the ground, and an arrow key stands it up. It only shows the inside: the nut stays whole.

```cadget
{ "play": [
  { "click": [7, 0, 30], "say": "Click the nut" },
  { "tool": "section", "section": { "point": [0, 0, 15], "normal": [0, 0, 1] } },
  { "key": "→", "say": "Stand the section up", "section": { "point": [0, 0, 15], "normal": [1, 0, 0] } }
] }
```

## Export for the printer

Print the nut standing, as it is here. The thread then needs no supports.

If a screw is too tight, undo the thread with `Ctrl+Z` and make it again with more clearance. How much
your printer needs depends on the printer and the filament.

```cadget
{ "play": [
  { "key": "Ctrl+E", "say": "Export the file for your slicer" }
] }
```
