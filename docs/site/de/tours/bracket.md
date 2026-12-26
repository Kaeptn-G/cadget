# Ein Winkel mit Schraubenlöchern

Ein Winkel, der ein Regal trägt, mit Löchern genau dort, wo du sie brauchst, und Rippen, damit er sich nicht
verbiegt. Du markierst Stellen mit Hilfslinien, kopierst ein Teil und verbindest Körper zu einem.

## Zeichne die Grundplatte

Zwei Werte mit einem Semikolon dazwischen: erst die Breite entlang der roten Achse, dann die Tiefe entlang der
grünen.

```say
{
  "Put the corner at the origin": "Setze die Ecke in den Ursprung",
  "Click the rectangle": "Klicke auf das Rechteck"
}
```

## Zieh die Wand hoch

Fang an der hinteren Ecke an. Mit dem Minus wächst das Rechteck zu dir hin statt von der Platte weg. Es teilt die
Oberseite in zwei Flächen, und du ziehst nur die schmale hoch.

```say
{
  "Click the back left corner of the top": "Klicke auf die Ecke hinten links auf der Oberseite",
  "Click the narrow strip": "Klicke auf den schmalen Streifen"
}
```

## Markiere die Stellen für die Löcher

Das Werkzeug {{Tape measure}} macht Hilfslinien: gestrichelte Linien, die dir beim Zeichnen helfen und nie gedruckt werden. Klicke
auf eine Kante, bewege die Maus über die Platte, sodass die Hilfslinie folgt, und tippe ein, wie weit sie von der Kante weg
sein soll.

```say
{
  "Click the left edge, then move right": "Klicke auf die linke Kante, dann fahre nach rechts",
  "Click the right edge, then move left": "Klicke auf die rechte Kante, dann fahre nach links",
  "Click the front edge, then move back": "Klicke auf die vordere Kante, dann fahre nach hinten"
}
```

## Bohre zwei Löcher

Wo sich zwei Hilfslinien kreuzen, rastet der Kreis ein. Ein Radius von 2,25 gibt ein 4,5 mm weites Loch, darin hat eine
M4-Schraube etwas Luft. Drückst du den Kreis so tief hinein, wie die Platte dick ist, wird er ein Loch.
{{Push/Pull}} bleibt in deiner Hand, für das zweite Loch reicht also ein Klick auf den Kreis.

```say
{
  "Click the left crossing": "Klicke auf die linke Kreuzung",
  "Click the right crossing": "Klicke auf die rechte Kreuzung",
  "Click the left circle": "Klicke auf den linken Kreis",
  "Click the right circle": "Klicke auf den rechten Kreis"
}
```

## Noch eines in die Wand

Es gibt auch Hilfspunkte. Klicke auf die Mitte der Oberkante, sperre mit der Pfeiltaste auf die blaue Achse und tippe
ein, wie weit es gehen soll: Minus heißt nach unten. Auf einer stehenden Fläche zeichnest du genauso.

```say
{
  "Click the middle of the wall’s front top edge": "Klicke auf die Mitte der vorderen Oberkante der Wand",
  "Lock the blue axis": "Sperre auf die blaue Achse",
  "Click the guide point": "Klicke auf den Hilfspunkt",
  "Click the circle": "Klicke auf den Kreis"
}
```

## Füge eine Rippe hinzu

Last auf der Platte würde den Winkel aufbiegen. Eine Rippe verhindert das. Zeichne ein Dreieck von Ecke zu Ecke;
kommt die letzte Linie wieder am Anfang an, wird daraus eine Fläche, die du ziehen kannst.

```say
{
  "Click the front left corner of the plate": "Klicke auf die Ecke vorne links auf der Platte",
  "Click the corner where plate and wall meet": "Klicke auf die Ecke, wo Platte und Wand sich treffen",
  "Click the top of the wall": "Klicke auf das obere Ende der Wand",
  "Click the first corner again": "Klicke wieder auf die erste Ecke",
  "Click the triangle": "Klicke auf das Dreieck"
}
```

## Kopiere sie auf die andere Seite

Rechts brauchst du dieselbe Rippe. Kopiere sie und füge sie ein: Die Kopie hängt am Cursor, bis du klickst oder
eintippst, wie weit sie vom Original weg ist. Die Platte ist 60 mm breit und die Rippe 4 mm, das sind also 56 mm entlang der
roten Achse und nichts entlang der anderen beiden.

```say
{
  "Click the rib": "Klicke auf die Rippe",
  "Copy it": "Kopiere sie",
  "Paste the copy": "Füge die Kopie ein"
}
```

## Mach ein Teil daraus

Die Rippen berühren den Winkel, sind aber noch eigene Körper. {{Boolean}} verbindet sie: Wähle alle drei aus, dann
{{Union}}, und klicke auf den Grundkörper, also den, zu dem die anderen dazukommen. In der App wechselt auch <kbd>B</kbd>
zwischen {{Union}}, {{Subtract}} und {{Intersect}}.

```say
{
  "Click the plate": "Klicke auf die Platte",
  "Hold Ctrl and click the left rib": "Halte Ctrl und klicke auf die linke Rippe",
  "Hold Ctrl and click the right rib": "Halte Ctrl und klicke auf die rechte Rippe",
  "Click the plate: it is the base": "Klicke auf die Platte: Sie ist der Grundkörper"
}
```

## Exportiere für den Drucker

Der Winkel lässt sich so drucken, wie er steht: Die Platte liegt flach, und die Rippen brauchen keine Stützen. Die
Hilfslinien kommen nicht in die Datei.

Damit du ihn später ändern kannst, speichere auch das Projekt mit <kbd>Ctrl</kbd>+<kbd>S</kbd>.

```say
{
  "Export the file for your slicer": "Exportiere die Datei für deinen Slicer"
}
```
