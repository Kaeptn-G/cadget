# Neuigkeiten

## 0.1.11 - 2026-12-31

### Neu

- **Farben.** Drücke `I`, wähle eine Farbe und klicke eine Fläche an. `Shift` + Klick färbt den ganzen Körper,
  `Alt` + Klick nimmt eine Farbe auf, die schon da ist. Auch der Punkt neben einem Körper oder einer Gruppe in der
  Gliederung färbt. Eine 3MF-Datei behält die Farben, und dein Slicer fragt, welches Filament er für jede nehmen
  soll. STL-Dateien kennen keine Farben. Agenten haben dafür `set_color`.
- **Boolesch behält die Farben.** Haben die Körper verschiedene, bietet die Karte auch an, dem ganzen Ergebnis die
  Farbe von einem davon zu geben.
- **3MF-Dateien importieren.** „Datei → Importieren“ und das Ziehen ins Fenster nehmen jetzt neben STL auch 3MF. Objekte,
  Teile, Namen, Plätze und Farben kommen mit, auch die Filamentfarben eines Slicers. Was der Slicer abziehen würde, ist
  abgezogen. Hast du mit feinem Pinsel gemalt, bekommt ein Dreieck seine überwiegende Farbe. Agenten haben dafür
  `import_3mf`.
- **Touchpad.** Schalte unten rechts „Touchpad“ ein, dann brauchst du keine Maus: Zwei Finger verschieben die Ansicht,
  auseinandergezogen zoomen sie, umeinander gedreht drehen sie sie. Mit `Shift` drehen und kippen sie sie. Ohne den
  Schalter bleibt alles, wie es war.
- **Beenden im Menü.** „Datei → Beenden“ oder `Ctrl+Q` schließt Cadget, auch wo Fenster keine Knöpfe haben. Gibt es
  ungespeicherte Änderungen, fragt es vorher.

## 0.1.10 - 2026-12-28

### Neu

- **Eine Fläche drehen.** Drücke zweimal `Q`, oder `Q` und „Fläche“, klicke einen Punkt auf einer Fläche an und bewege
  die Maus oder tippe Grad ein: Eine Wand neigt sich, aus einem Quader wird ein Keil, ein Zylinder bekommt eine schräge
  Oberseite. Die Flächen daneben folgen; kann eine nicht eben bleiben, bekommt sie Knicke. Die Pfeiltasten wählen die
  Achse. Agenten haben dafür `rotate_face`.

### Behoben

- Eine Distanz, die du beim Verschieben tippst, gilt wieder, auch wenn du die Maus vorher nur ein kleines Stück bewegt
  hast. Weit herangezoomt verlangte Cadget, erst die Maus zu bewegen.
- Was du auf den Schnitt einer offen gehaltenen Schnittansicht verschiebst, liegt genau darauf.
- Cadget sucht nach einer neuen Version, wenn du es an einem Tag zum ersten Mal startest. Bisher mussten 24 Stunden
  vergehen. Nach einem langen Abend suchte es am nächsten Morgen also nicht.
- Suchst du einen Befehl nach dem, was du tun willst, etwa „abrunden“, steht die passende Option jetzt ganz oben, hier
  Rundung. Bisher konntest du das Werkzeug so bekommen, wie du es zuletzt benutzt hast.

## 0.1.9 - 2026-12-28

### Neu

- **Befehle suchen.** Drücke `Ctrl+F` und tippe einen Teil des Namens ein, oder was du tun willst, etwa „loch“ oder
  „messen“. Die Suche findet Werkzeuge, Menüeinträge, Optionen und Vorlagen und zeigt ihre Tasten. Was du gerade tust,
  wartet solange.

### Besser

- **Die Schnittansicht öffnet nur, was du auswählst**, und schneidet auch nur das; alles andere bleibt ganz. Ist
  nichts ausgewählt, fragt sie zuerst nach einem Körper. `Ctrl` + Klick nimmt weitere dazu.
- **Sieh die Achse des Schnitts.** X, Y und Z unten rechts zeigen, an welche Achse die Ebene gebunden ist. Klicke
  eine andere an, um zu wechseln.
- **Ein anderes Werkzeug beendet die Schnittansicht**, ohne etwas zu schneiden. Um in einem Körper zu arbeiten,
  klicke vorher auf Offen lassen.
- **Das Fenster wird nicht mehr zu schmal für die Werkzeuge.** Lange Dateinamen werden auch gekürzt.
- **Ein Import reicht nicht mehr in ein Projekt, das du währenddessen öffnest.** In seltenen Fällen fragte Cadget dort
  noch nach seinen Teilen.
- **Runde Kanten, die an einer Wand enden, kannst du mit jedem Maß abschrägen und runden, das hineinpasst**, etwa den
  Rand eines Zylinders, der zum Teil in einem Block steckt. Bisher war das oft angeblich zu groß, auch bei kleinen Maßen.
- **Verschieben mit der Maus geht in Schritten von mindestens 0,1 mm**, damit nichts unsichtbar knapp danebenliegt.
  Punkte, Kanten und Flächen, an denen es einrastet, trifft es weiter genau. Für feinere Schritte tippst du den Weg ein.

## 0.1.8 - 2026-12-27

### Neu

- **Fasen und runde Kanten.** Das neue Werkzeug Kanten (`U`) schrägt Kanten flach ab oder rundet sie, mit dem Maß,
  das du eintippst. Klicke einzelne Kanten an, eine Fläche für alle ringsum, oder `Ctrl` + Klick für den ganzen
  Körper; der Rand eines Lochs ist ein Klick. Kanten zwischen Wand und Boden bekommen stattdessen Material dazu.
  KI-Agenten können es benutzen.

### Besser

- **Tippe `Alt` an, um ein Werkzeug umzuschalten**, etwa zwischen Kopie und Original, Stange und Loch, Fase und
  Rundung. Bisher war das `Ctrl`, und das kam `Ctrl` + Klick in die Quere. Gehalten schaltet `Alt` weiter das Einrasten aus.
- **Das Installationsprogramm für Windows braucht keinen Administrator mehr.** Wähle „Only for me“ (nur für mich)
  oder „For all users of this computer“ (für alle Benutzer). Wenn du Cadget schon hast, bleibt es für alle
  installiert, und Updates fragen weiter nach einem Administrator. Um das zu ändern, deinstalliere Cadget zuerst
  und installiere dann die neue Version.

## 0.1.7 - 2026-12-27

### Neu

- **Cadget spricht Deutsch**, und seine Website auch. Das Programm richtet sich nach der Sprache deines
  Systems; unter Ansicht → Sprache wählst du eine andere. Auf der Website wechselst du oben rechts.
- **Neues Projekt und zuletzt geöffnete Dateien.** `Ctrl+N` beginnt ein leeres Projekt, und Datei → Zuletzt
  geöffnet zeigt die letzten zehn, die du offen hattest. Cadget fragt, bevor ungespeicherte Änderungen
  verloren gehen.
- **Updates direkt in Cadget.** Wenn du beim ersten Start ja sagst, sucht Cadget einmal am Tag nach einer
  neuen Version. Mit Hilfe → Nach Updates suchen… geht das jederzeit. Das Installationsprogramm für Windows
  und die Pakete für Ubuntu und Debian werden für dich heruntergeladen, geprüft und geöffnet.
- **Vorlagen.** Das neue Werkzeug `E` bringt Umrisse für Muttern, Langlöcher, Gehäuse, Schlüssellöcher,
  Motorwellen und Löcher ohne Stützen. Klicke die Mitte auf einer Fläche an, tippe die Größe ein, dann
  drücke oder ziehe. Bearbeiten → Als Vorlage speichern… behält die Auswahl für alle deine Projekte.
  KI-Agenten können beides benutzen.
- **Schraubengewinde.** Das neue Werkzeug Gewinde (`H`) macht Gewindestangen und Gewindelöcher, M3 bis M20
  oder jede andere Größe. Löcher bekommen etwas Luft, damit sich eine gedruckte oder gekaufte Schraube darin
  dreht. KI-Agenten können es benutzen.
- **Eine neue Tour für den Anfang:** eine lange Mutter mit Gewinde, in fünf Schritten. Du machst sie auf der
  Website, ohne etwas zu installieren.

### Besser

- **Die Verbindung für KI-Agenten aus- und einschalten** mit Agent → Agenten dürfen sich verbinden. Cadget
  merkt es sich.
- **Das Installationsprogramm für Windows findet dein bisheriges Cadget.** Ein Update kommt in denselben
  Ordner, auch wenn du einen eigenen gewählt hast.
- **Reparieren findet Oberflächen, die sich selbst durchdringen**, zum Beispiel Teile in einer STL-Datei, die
  sich überlappen. Überlappende Teile werden zu einem verbunden. Was nicht eindeutig ist, wird wie bisher rot
  markiert, und der Export warnt davor.

### Behoben

- Drücken/Ziehen scheitert nicht mehr an einer Fläche, auf der sich drei Linien fast in einem Punkt treffen.
  Exportierte Dateien hatten an solchen Stellen einen Spalt ohne Breite.
- Eine STL-Datei, die noch importiert wird, landet nicht mehr in einem anderen Projekt, das du inzwischen
  öffnest.
- Öffnest du ein Projekt, schließt sich, was für das alte noch offen war, zum Beispiel eine Warnung beim
  Export.
- Eine Kugel, die du in einer geöffneten Gruppe zeichnest, kommt in diese Gruppe.

## 0.1.6 - 2026-12-25

Das erste Update nach 0.1.5.

### Neu

- **Export für deinen Slicer als 3MF.** `Ctrl+E` bietet jetzt 3MF und STL an. Eine 3MF-Datei behält die Namen
  und die Größe, und eine Gruppe kommt als ein Objekt an, mit einem Teil für jeden Körper.
- **Eigene Tastenkürzel.** Bearbeiten → Tastenkürzel… zeigt alles, was eine Taste haben kann, und du kannst
  sie ändern.
- **Kopieren und Einfügen.** `Ctrl+C` und `Ctrl+V` hängen eine Kopie an den Cursor; klicke, wo sie hinkommt,
  oder tippe ein, wie weit.
- **In Teile trennen.** Enthält eine STL-Datei mehrere Teile, fragt Cadget, ob es aus jedem einen Körper
  machen soll. Später findest du das im Menü Bearbeiten und in der Gliederung.
- **Für KI-Agenten:** die Werkzeuge `export_3mf` und `separate`, und `boolean` nimmt mehrere Körper auf
  einmal.

### Besser

- **Werkzeuge fangen bei der Auswahl an.** Wähle zuerst aus, dann drücke die Taste von Verschieben, Drehen,
  Skalieren oder Drücken/Ziehen, und bewege die Maus oder tippe ein Maß ein. Boolesch geht mit mehr als zwei
  Körpern.
- **Reparieren kann viel mehr.** Es kommt mit Teilen zurecht, die sich berühren, mit überzähligen und
  fehlenden Flächen und mit Löchern jeder Größe. Was es nicht reparieren kann, ohne zu raten, markiert es rot und
  zeigt es dir.
- **Einrasten hält sich an das, was du siehst.** Der Cursor springt nicht mehr zu Kanten, die ein Körper
  verdeckt. Drücke `V`, um durch alle Körper zu sehen und sie wieder zu erreichen.
- **Nichts geht aus Versehen verloren.** Cadget fragt, bevor es sich schließt oder ein anderes Projekt
  öffnet, solange Änderungen nicht gespeichert sind, und eine volle Festplatte zerstört nicht mehr die Datei,
  die du hattest.

### Behoben

- Eine kaputte Projektdatei wird mit einer Begründung abgelehnt, statt dass Cadget später abstürzt.
- Vorschauen folgen, wenn ein Agent das Modell darunter ändert.
- Hohle Teile bleiben hohl, wenn du sie importierst.

Für Macs gibt es keine neuen Versionen mehr, bis jemand sie dort testen kann; die letzte ist 0.1.5.
