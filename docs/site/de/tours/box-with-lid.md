# Eine runde Dose mit Deckel

Zwei Teile, die zusammenpassen, vom leeren Fenster bis zur Datei für den Drucker. Sieh dir jeden Schritt an
oder mach ihn selbst: Die Werkzeuge auf dieser Seite funktionieren wie die in der App.

## Zeichne einen Kreis

Du musst ein Maß nie mit der Maus treffen. Wartet ein Werkzeug auf eines, tippe es einfach ein. Hier ist es
der Radius, in Millimetern.

```say
{
  "Put the center at the origin": "Setze den Mittelpunkt in den Ursprung"
}
```

## Zieh ihn hoch

So geht fast alles: Klicke an, was du meinst, dann drücke die Taste für das, was damit passieren soll. Aus der
flachen Form wird etwas mit Volumen, 40 mm hoch. Cadget nennt das einen *Körper*.

```say
{
  "Click the circle": "Klicke auf den Kreis"
}
```

## Zeichne die Öffnung

Fährst du über den Rand, zeigt die App seinen Mittelpunkt, und du kannst ihn genau anklicken. Der neue Kreis lässt
einen 2 mm breiten Ring übrig: die Wand der Dose.

```say
{
  "Click the center of the top": "Klicke auf den Mittelpunkt der Oberseite"
}
```

## Drück sie hinein

Der Klick wählt die ganze Dose aus, und {{Push/Pull}} nimmt die Fläche unter dem Cursor. Lass die Maus also, wo
sie ist. Ein Minus drückt in den Körper hinein, statt aus ihm herauszuziehen. Der Körper ist 40 mm hoch, es bleiben also
2 mm für den Boden.

```say
{
  "Click the disc": "Klicke auf die Scheibe"
}
```

## Beginne daneben den Deckel

Ist neben der Dose kein Platz, zoome mit dem Mausrad heraus. Wo genau der Deckel hinkommt, ist egal,
solange er auf der roten Achse liegt.

Diese Platte ist ein eigener Körper. Körper bleiben getrennt, auch wenn sie sich berühren, bis du sie selbst
verbindest.

```say
{
  "Click the red axis, right of the box": "Klicke rechts neben der Dose auf die rote Achse",
  "Click the new circle": "Klicke auf den neuen Kreis"
}
```

## Gib ihm einen Rand, der passt

Der Rand reicht in die Dose und hält den Deckel. Warum 27,8 und nicht 28? Gedruckte Wände werden etwas
dicker als gezeichnet. Mit einem Spalt von 0,2 mm ringsum gleitet der Deckel hinein. Sitzt er bei deinem Drucker zu
fest oder zu locker, ändere diese Zahl.

```say
{
  "Click the center of the plate": "Klicke auf den Mittelpunkt der Platte",
  "Click the disc": "Klicke auf die Scheibe"
}
```

## Höhle den Rand aus

Ein voller Rand kostet nur Filament. Übrig bleibt ein 2 mm breiter Ring auf einer 3 mm dicken Platte.

```say
{
  "Click the center of the lip": "Klicke auf den Mittelpunkt des Rands",
  "Click the disc": "Klicke auf die Scheibe"
}
```

## Dreh den Deckel um

Passt er? Probiere es aus, bevor du druckst. {{Lay flat}} will zuerst die Fläche, die aufliegen soll, dann die, auf der
sie liegen soll. Der Deckel dreht sich von selbst um, und beide Flächen liegen auf derselben Höhe.

```say
{
  "Click the narrow ring around the lip": "Klicke auf den schmalen Ring um den Rand",
  "Click the rim of the box": "Klicke auf die Oberkante der Dose"
}
```

## Setz ihn auf die Dose

Sobald du die Taste drückst, hängt der Deckel am Cursor, gehalten in der Mitte seiner Unterseite. Die Pfeiltaste hält
ihn auf der roten Achse, so kann er nicht nach oben, unten oder zur Seite rutschen. Fahre über die Oberkante der Dose, um
ihren Mittelpunkt zu finden.

```say
{
  "Click the lid": "Klicke auf den Deckel",
  "Lock the red axis": "Sperre auf die rote Achse",
  "Click the center of the box": "Klicke auf den Mittelpunkt der Dose"
}
```

## Schau hinein

Die Schnittansicht versteckt eine Seite von dem, was du auswählst, und färbt das Material, durch das die Ebene geht.
Alles andere bleibt ganz, nimm also die Dose mit <kbd>Ctrl</kbd> + Klick dazu. Du siehst den Rand in der Wand und den Spalt dazwischen.

Durchgeschnitten ist nichts: Drücke noch einmal <kbd>X</kbd>, und die Dose ist wieder ganz.

```say
{
  "Click the lid": "Klicke auf den Deckel",
  "Hold Ctrl and click the box": "Halte Ctrl und klicke auf die Dose",
  "Cut across the green axis": "Schneide quer zur grünen Achse"
}
```

## Exportiere für den Drucker

Beide Teile lassen sich am besten so drucken, wie du sie gebaut hast: flach auf dem Boden und ohne Stützen. Nimm also
das Verschieben und das Umdrehen zurück, dann exportiere eine 3MF-Datei und öffne sie in deinem Slicer.

Damit du die Dose später ändern kannst, speichere auch das Projekt mit <kbd>Ctrl</kbd>+<kbd>S</kbd>.

```say
{
  "Take back the move": "Nimm das Verschieben zurück",
  "Take back the turn": "Nimm das Umdrehen zurück",
  "Export the file for your slicer": "Exportiere die Datei für deinen Slicer"
}
```
