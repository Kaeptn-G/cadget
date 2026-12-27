# Eine lange Mutter mit Gewinde

Eine Mutter, die zwei M10-Gewindestangen verbindet. Du beginnst mit einer fertigen Form, ziehst sie hoch und
schneidest ein Gewinde hinein. Sieh dir jeden Schritt an oder mach ihn selbst: Die Werkzeuge auf dieser Seite
funktionieren wie die in der App.

## Beginne mit einem Sechseck

Vorlagen sind Formen, die man oft braucht. Beim Sechseck tippst du ein, wie weit zwei gegenüberliegende Seiten
auseinander liegen, in Millimetern: 17 passt zu einem 17er-Schlüssel, einer üblichen Größe für M10.

Du musst ein Maß nie mit der Maus treffen. Wartet ein Werkzeug auf eines, tippe es einfach ein.

```say
{
  "Put the middle at the origin": "Setze die Mitte in den Ursprung"
}
```

## Zieh es hoch

So geht fast alles: Klicke an, was du meinst, dann drücke die Taste für das, was damit passieren soll. Aus der
flachen Form wird etwas mit Volumen, 30 mm hoch. Cadget nennt das einen *Körper*.

```say
{
  "Click the hexagon": "Klicke auf das Sechseck"
}
```

## Schneide das Gewinde

Das Werkzeug {{Thread}} macht Gewindestangen und Gewindelöcher. In der App wählst du die Größe auf der Karte unter den Werkzeugen; am Anfang
steht dort M10. Du sagst nur, wo das Loch beginnt und wie tief es wird: 30 mm gehen ganz hindurch.

Cadget macht das Loch 0,3 mm weiter als die Schraube, damit sich eine gedruckte oder gekaufte darin dreht.

```say
{
  "Click the middle of the top": "Klicke auf die Mitte der Oberseite"
}
```

## Schau hinein

Wähle zuerst die Mutter aus. Die Schnittansicht versteckt eine Seite von ihr, und du siehst das Gewinde von oben bis unten. Am Anfang liegt
sie parallel zum Boden, eine Pfeiltaste stellt sie auf. Sie zeigt nur das Innere: Die Mutter bleibt ganz.

```say
{
  "Click the nut": "Klicke auf die Mutter",
  "Stand the section up": "Stelle den Schnitt auf"
}
```

## Exportiere für den Drucker

Drucke die Mutter stehend, so wie hier. Dann braucht das Gewinde keine Stützen.

Geht eine Schraube zu schwer hinein, nimm das Gewinde mit `Ctrl+Z` zurück und mach es mit mehr Spiel noch einmal.
Wie viel es sein muss, hängt von deinem Drucker und vom Filament ab.

```say
{
  "Export the file for your slicer": "Exportiere die Datei für deinen Slicer"
}
```
