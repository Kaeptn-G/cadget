# Eine hohle Kugel aus zwei Hälften

Eine geschlossene hohle Form ist schwer zu drucken: Stützen im Inneren bekämst du nie wieder heraus. Darum schaust du
hinein, höhlst die Kugel aus, schneidest sie durch und verbindest die Hälften nach dem Drucken mit Stiften.

## Setz eine Kugel in eine Kugel

Beide Kugeln sitzen im Ursprung, die zweite verschwindet also in der ersten. Der Raum dazwischen wird die Wand. Sie
ist 9 mm dick, das lässt Platz für die Stifte.

```say
{
  "Put the center at the origin": "Setze den Mittelpunkt in den Ursprung",
  "Use the same center again": "Nimm noch einmal denselben Mittelpunkt"
}
```

## Schau hinein und höhle sie aus

Was du nicht siehst, kannst du nicht anklicken. Die Schnittansicht öffnet den Körper, den du auswählst: Sie versteckt die obere
Hälfte der äußeren Kugel, und du kommst an die innere. Ein anderes Werkzeug würde die Ansicht beenden, klicke darum zuerst auf {{Keep open}}. {{Subtract}} nimmt den zweiten Körper, den du anklickst, vom ersten weg.

```say
{
  "Click the outer ball": "Klicke auf die äußere Kugel",
  "Click the outer ball near its rim": "Klicke nahe am Rand auf die äußere Kugel",
  "Click the inner ball": "Klicke auf die innere Kugel"
}
```

## Schneide sie durch, mit Stiften

Bis jetzt zeigt der Schnitt nur das Innere. {{Cut}} teilt die Kugel wirklich an dieser Ebene. Setze vorher zwei Stifte
in die Wand: Cadget macht die Löcher in beide Hälften, etwas weiter als die Stifte, und lehnt eine Stelle ab, an der die
Wand zu dünn würde.

```say
{
  "Click the middle of the wall on the right": "Klicke rechts auf die Mitte der Wand",
  "Click the middle of the wall on the left": "Klicke links auf die Mitte der Wand"
}
```

## Nimm die Hälften auseinander

Die Kugel sieht wieder ganz aus, aber es sind jetzt zwei Körper, und die Stifte liegen daneben. Klicke auf die obere
Hälfte, damit nur sie ausgewählt ist. Drei Werte mit Semikolons verschieben sie entlang der roten, grünen und blauen
Achse.

```say
{
  "Click the upper half": "Klicke auf die obere Hälfte"
}
```

## Dreh die untere Hälfte um

Die obere Hälfte liegt schon flach auf dem Boden. Die andere steht auf ihrer runden Seite, unter dem Boden.
{{Lay flat}} legt sie auf ihre Schnittfläche.

```say
{
  "Click the cut face of the lower half": "Klicke auf die Schnittfläche der unteren Hälfte"
}
```

## Exportiere für den Drucker

Beide Hälften liegen auf ihrer flachen Seite und werden nach oben schmaler, sie brauchen außen also keine Stützen. Innen
hängt die Kuppel oben vielleicht etwas durch, aber das sieht niemand.

Stecke nach dem Drucken die Stifte in eine Hälfte und drücke die andere darauf. Sitzen sie locker, nimm einen Tropfen
Kleber.

```say
{
  "Export the file for your slicer": "Exportiere die Datei für deinen Slicer"
}
```
