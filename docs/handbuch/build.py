"""Build the German beginner's handbook using the checked-in photographs."""

from layout import Book, L, R, W, FULL, HALF, RIGHT, INK, WHITE, RUST, GREY, GOLD, TEAL

chapters = [
    (3, "Die Dunkelkammer"),
    (4, "Das erste RAW öffnen"),
    (5, "Filmstreifen und Kontaktbogen"),
    (7, "Schwarzweiss entwickeln"),
    (8, "Farbe entwickeln"),
    (9, "Filmnegative digitalisieren"),
    (11, "Zuschneiden und ausrichten"),
    (12, "Abwedeln und nachbelichten"),
    (13, "Staub und Kratzer entfernen"),
    (14, "Schärfen und Druck vorbereiten"),
    (15, "TIFF und JPEG exportieren"),
    (16, "Eine Serie entwickeln"),
    (17, "Tastenkürzel"),
    (18, "Wenn etwas nicht klappt"),
]
b = Book()


def chapter(n, title, subtitle, part=0):
    start, name = chapters[n - 1]
    assert start + part == b.n + 1
    b.page(f"KAPITEL   {n:02}", title, subtitle, name)


def cover():
    b.page("", "Vom RAW zum Abzug")
    b.rect(L, 43, 12, 12, GOLD)
    b.text(L + 21, 54, "MIMIZAN LAB", 14, "Bold")
    b.text(R, 54, "DESKTOP     /     0.99.42", 10, "Bold", GREY, "right")
    b.line(L, 71, R, 71, INK)
    b.text(L - 2, 143, "Vom RAW zum Abzug", 53, "Serif")
    b.text(L, 177, "Eine Dunkelkammer für digitale Aufnahmen und Film", 20, "Italic")
    b.picture("heath", L, 211, FULL, 444)
    b.caption(L, 672, "Heide im Morgennebel   /   andabata   ·   Canon EOS 7D   ·   Plate")
    b.line(L, 710, R, 710, INK)
    b.text(L, 741, "Handbuch für Einsteiger", 21, "Serif")
    b.text(L, 765, "Mit Bildbeispielen und Schritt-für-Schritt-Anleitungen", 11)
    b.text(R, 741, "DE", 11, "Bold", RUST, "right")
    b.text(R, 765, "Zum Inhalt   ›", 11, "Bold", TEAL, "right")
    b.link(R - 100, 746, 100, 30, 2)

    b.page("ORIENTIERUNG", "Wo möchtest du anfangen?",
           "Klicke auf ein Kapitel. Über «Inhalt» unten links kommst du jederzeit hierher zurück.")
    for x, name, hint, target in [
        (L, "heath", "Kamera-RAW   /   Seite 4", 4),
        (RIGHT, "shelter", "Filmnegativ   /   Seite 9", 9),
    ]:
        b.picture(name, x, 131, HALF, 113)
        b.text(x, 262, hint, 10, "Bold", TEAL)
        b.link(x, 131, HALF, 140, target)
    for i, (p, title) in enumerate(chapters, 1):
        y = 300 + (i - 1) * 27.8
        b.line(L, y - 18, R, y - 18)
        b.text(L, y, f"{i:02}", 10, "Bold", RUST)
        b.text(L + 36, y, title, 12)
        b.text(R, y, str(p), 11, "Bold", align="right")
        b.link(L, y - 18, FULL, 27, p)
    b.line(L, 673, R, 673)
    b.text(L, 692, "Zum Mitnehmen: Checkliste für den ersten Abzug", 10, "Bold", TEAL)
    b.text(R, 692, "20", 10, "Bold", TEAL, "right")
    b.link(L, 675, FULL, 25, 20)
    b.note("Für deinen ersten Versuch",
           "Öffne ein Bild, das du gut kennst. Probiere zuerst nur Helligkeit und Kontrast aus. "
           "Speichere einen kleinen Abzug als JPEG. Die englischen Namen im Text findest du so im Programm wieder.")


def start():
    chapter(1, "Die Dunkelkammer", "Das Bild in der Mitte ist dein Abzug. Die drei Bereiche darum haben je eine Aufgabe.")
    b.picture("gui-darkroom", L, 128)
    b.arrow(1, 174, 206, 141, 206)
    b.arrow(2, 261, 348, 261, 378)
    b.arrow(3, 418, 181, 447, 181)
    b.caption(L, 461, "Die Ziffern im Bild entsprechen den Tasten 1, 2 und 3. Jede Taste blendet ihren Bereich ein oder aus.")
    b.steps(491, [
        ("Negative   /   Die Aufnahme",
         "Links siehst du Kamera und Dateinamen. Für ein normales Kamerabild musst du hier nichts ändern. Bei einem Filmscan öffnest du hier Development."),
        ("Enlarger   /   Der Vergrösserer",
         "Unten entscheidest du dich für Schwarzweiss oder Farbe. Mit dem Graukeil darunter stellst du die Helligkeit und den Kontrast für das ganze Bild ein."),
        ("Print   /   Das fertige Bild",
         "Rechts legst du Format, Rand und Schärfung fest. Das kleine Bild zeigt einen Ausschnitt der Ausgabe. Mit Export schreibst du eine neue Bilddatei."),
    ], gap=24)
    b.note("Mehr Platz für die Fotografie",
           "Drücke Tab, um alle drei Bereiche auszublenden. Nochmals Tab zeigt alle drei. "
           "Mit F1 öffnest du die Kurzhilfe. Bleibt die Maus über einem Regler stehen, erscheint oft eine Erklärung.")

    chapter(2, "Das erste RAW öffnen", "Ein RAW enthält die Messwerte der Kamera. Mimizan macht daraus ein sichtbares Bild.")
    b.picture("hilfe", L, 133, 181)
    b.steps(151, [
        ("Die Dunkelkammer starten",
         "Öffne Mimizan Lab. Im entpackten Windows-Paket heisst das Programm mimizan-gui.exe, unter Linux mimizan-gui."),
        ("Eine Aufnahme wählen",
         "Ziehe eine RAW-Datei aus dem Explorer oder Finder ins Fenster, etwa eine CR2, NEF, ARW oder DNG. Warte, bis dein Bild erscheint."),
        ("Einen Ordner durchsehen",
         "Du kannst auch einen ganzen Ordner ins Fenster ziehen. Mit B öffnest du den Filmstreifen. Klicke dort einmal auf ein Bild."),
    ], x=246, w=R - 246, gap=25, stop=407)
    b.picture("ordner", L, 421, 346)
    b.arrow(1, 161, 437, 161, 461)
    b.arrow(2, 132, 524, 112, 508)
    b.step(1, 446, "Orange", "Diese Aufnahme ist gerade geöffnet.", 407, 144)
    b.step(2, 520, "Ordner", "Ein Klick öffnet den Unterordner.", 407, 144)
    b.text(L, 592, "Was passiert mit meiner Datei?", 19, "Serif")
    b.para(L, 616, "Wenn Mimizan beim Wechseln nachfragt, bewahrt Save deine Bearbeitung auf. "
           "Neben dem RAW liegt dann zum Beispiel «01 Heath.recipe.json». Dieses Rezept merkt sich deine Einstellungen. "
           "Das Original bleibt unverändert. Mit Don’t save verwirfst du die noch nicht gespeicherten Änderungen.")
    b.note("Rezept und Abzug sind zwei verschiedene Dinge",
           "Bewahre RAW und Rezept zusammen auf, auch beim Umziehen auf eine andere Festplatte. "
           "Zum Verschicken brauchst du ein Bild: Wähle dafür unter Print den JPEG-Export (Seite 15).")


def contact():
    chapter(3, "Vom Filmstreifen zum Kontaktbogen", "Mit G siehst du den Ordner auf einen Blick. Mit G kommst du auch wieder zurück.")
    b.picture("auswahl", L, 132)
    b.arrow(1, 166, 181, 140, 178)
    b.arrow(2, 182, 287, 156, 287)
    b.arrow(3, 290, 175, 265, 201)
    b.caption(L, 337, "Der orange Rahmen zeigt die Auswahl. «1 selected» bedeutet: Eine Aufnahme ist ausgewählt.")
    b.steps(369, [
        ("Im Ordner blättern",
         "Klicke auf einen Ordner oder mit Up one level eine Ebene höher. Bei vielen Ordnern scrollst du über der Ordnerzeile seitwärts. Folders klappt die Zeile ein."),
        ("Auswählen oder öffnen",
         "Ein Klick wählt aus, ein Doppelklick öffnet das Bild. Mit Shift und Klick wählst du eine Reihe, mit Strg und Klick einzelne Bilder dazu oder ab. Auf dem Mac nimmst du Cmd."),
        ("Zwei bis vier Aufnahmen vergleichen",
         "Wähle die Bilder und klicke auf Compare. Zoome mit dem Mausrad und ziehe den Ausschnitt auf eine wichtige Stelle. Die Bilder bewegen sich gemeinsam."),
    ], gap=24, stop=578)
    b.picture("gui-contact-sheet", L, 589, 118, crop=(6, 64, 209, 236))
    b.text(188, 612, "Favorit oder Auswahl?", 16, "Serif")
    b.para(188, 635, "P setzt den roten Kreis, 1 bis 5 vergeben Sterne. "
           "Mit Picks findest du die Favoriten wieder. Zum Export musst du sie noch auswählen.", R - 188, 10.7, 14.6)
    b.note("Vorm Export nachzählen",
           "Strg+A wählt alle Treffer des aktuellen Filters, nicht nur die gerade sichtbare Reihe. "
           "Kontrolliere die Zahl neben «selected». Clear hebt die Auswahl auf. Ordner werden nie mitgedruckt.", True)

    chapter(3, "Vorschau oder fertiger Kontaktabzug?", "«Print previews» verändert nur die Ansicht. Erst «Export…» schreibt eine Datei.", 1)
    for y, name, title in [(131, "miniaturen", "A    /    Schnellansicht – hier mit eingeschalteter Negativansicht"),
                           (284, "vorschau", "B    /    Print previews – dieselben Aufnahmen als kleine Abzüge")]:
        b.text(L, y + 7, title, 10, "Bold")
        b.picture(name, L, y + 17)
    b.picture("status", L, 428)
    b.steps(474, [
        ("Die Entwicklung ansehen",
         "Schalte oben Print previews ein. Mimizan berechnet die sichtbaren Bilder nacheinander aus den Rezepten. Für das offene Bild zählt deine aktuelle Bearbeitung."),
        ("Warten oder abbrechen",
         "Previews ready bedeutet: Die sichtbaren Bilder sind fertig. Beim Scrollen kommen neue dazu. Stop bringt dich zu den schnellen Miniaturen zurück. Retry wiederholt fehlgeschlagene Vorschauen."),
        ("Einen Kontaktabzug speichern",
         "Wähle die Bilder aus und klicke auf Export… und dann Contact sheet · JPEG. Lege unter Frames across die Bilder pro Zeile fest. Wähle den Unterordner und bestätige mit Export."),
    ], gap=23)
    b.note("Wie gross wird der Bogen?",
           "Die Datei ist 2480 Pixel breit bei 300 dpi. Sechs Bilder pro Zeile lassen je 374 × 374 Pixel Platz. "
           "Für einen grossen Einzelabzug exportierst du das Foto separat. Die Vorschau muss dafür nicht laufen.")


def enlarger():
    chapter(4, "Ein Abzug in Schwarzweiss", "Was lenkt deinen Blick auf die Heide, wenn das Violett wegfällt?")
    b.pair(132, "heath", "grau", "Plate   /   Farbe", "Monochrome   /   Grautöne", 162)
    b.picture("filter", L, 343)
    b.arrow(1, 248, 324, 272, 350)
    b.arrow(2, 109, 435, 128, 396)
    b.arrow(3, 407, 324, 391, 368)
    b.steps(469, [
        ("Mit Monochrome beginnen",
         "Drücke 2, falls der Enlarger fehlt. Wähle Monochrome und zunächst Native. Schau, ob sich die dunklen Büsche noch voneinander abheben."),
        ("Tonwerte am Graukeil einstellen",
         "Ziehe im Balken nach rechts für einen helleren, nach links für einen dunkleren Abzug. "
         "Drehe darüber das Mausrad nach oben für mehr Kontrast, nach unten für weniger. Das mittlere Grau bleibt beim Kontrastwechsel weitgehend gleich."),
        ("Farben in Grau übersetzen",
         "Vergleiche Native mit Y8 (Gelb) oder R25 (Rot). Ein Rotfilter macht einen blauen Himmel meist dunkler und rote Flächen heller. Bei einem reinen Schwarzweissscan fehlen diese Farbinformationen."),
    ], gap=23)
    b.note("Der Vergleich am Graukeil",
           "Ein Doppelklick auf den Graukeil zeigt die Grundbelichtung, ein zweiter holt deine Einstellung zurück. "
           "Beurteile zuerst die wichtigen Mitteltöne, nicht die hellste Stelle in der Sonne.")

    chapter(5, "Einen Farbabzug machen", "Mit Plate wählst du Farbe. Der Graukeil arbeitet genauso wie in Schwarzweiss.")
    b.pair(132, "dark", "heath", "A    /    Länger belichtet, tiefere Schatten", "B    /    Kürzer belichtet, mehr Zeichnung", 162)
    b.picture("farbe", L, 344)
    b.arrow(1, 345, 326, 323, 351)
    b.arrow(2, 117, 462, 143, 399)
    b.arrow(3, 461, 462, 435, 431)
    b.steps(497, [
        ("Plate und Camera wählen",
         "Camera verwendet die Farbwiedergabe deiner Kamera als Ausgangspunkt. "
         "Probiere zum Vergleich Vivid für kräftige Farben oder Documentary für zurückhaltende Blau- und Grüntöne."),
        ("Die Belichtungszeit vergleichen",
         "Zwischen A und B liegt eine Blendenstufe. Schau unten links auf die Heide. Ziehe im Graukeil nach rechts, bis du dort die feinen Zweige erkennst."),
        ("Mit R und B den Farbstich korrigieren",
         "Wirkt eine graue Fläche zu blau? Bewege den unteren Regler B ein wenig nach links. "
         "R steuert Rot. Ein Doppelklick auf einen Regler setzt nur diese Lampe auf null."),
    ], gap=22)
    b.note("Welche Farbe hatte das Licht?",
           "Der Nebel neben der Sonne darf warm bleiben. Suche für die Beurteilung etwas, das tatsächlich neutral war. "
           "Ändere immer nur eine Lampe und vergleiche mit einem zweiten Doppelklick.")


def film():
    chapter(6, "Vom Film zur RAW-Datei", "Fotografiere dein Negativ auf dem Leuchttisch oder öffne einen RAW-Scan.")
    b.pair(132, "scan", "shelter", "Der Scan   /   Das Licht durch den Film", "Der Abzug   /   Die Hütte unter den Wolken", 170)
    b.text(L, 356, "So fotografierst du ein Negativ", 21, "Serif")
    b.steps(388, [
        ("Film vorbereiten",
         "Entferne losen Staub mit einem Blasebalg. Lege den Film plan über eine gleichmässig helle Fläche. "
         "Decke freies Licht rundherum ab, damit es nicht ins Objektiv streut."),
        ("Kamera parallel zum Film ausrichten",
         "Nutze ein Stativ oder ein Reprostativ. Kontrolliere in der vergrösserten Kameraansicht, ob Mitte und Ecken gleich scharf sind. Stelle sorgfältig auf das Filmkorn scharf."),
        ("Etwas unbelichteten Film mit aufnehmen",
         "Lass einen schmalen Streifen des klaren Filmrands im Bild. Er dient später als Referenz. "
         "Belichte so, dass dieser helle Rand im RAW noch nicht ausfrisst."),
        ("Das RAW direkt öffnen",
         "Ziehe die Datei in Mimizan. Kehre die Tonwerte vorher nicht um. Mimizan belichtet das virtuelle Papier durch dein Negativ: Wo mehr Licht durchkommt, wird der Abzug dunkler."),
    ], gap=23)
    b.note("Vor der ganzen Rolle ein Bild prüfen",
           "Kontrolliere an Schrift oder einem vertrauten Motiv, ob die Aufnahme seitenrichtig ist. "
           "Mimizan 0.99.42 kann drehen, aber nicht spiegeln. Wende bei Bedarf den Film und fotografiere ihn erneut.", True)

    chapter(6, "Das Negativ entwickeln", "Öffne mit 1 den Bereich Negative und klappe Development auf.", 1)
    b.picture("gui-negative", L, 132, FULL, crop=(240, 45, 782, 392))
    b.caption(L, 472, "Schwarzweissfilm, gescannt mit einem Plustek OpticFilm 8100. Der dunkle Rand oben gehört zum Scan.")
    b.picture("gui-negative", L, 517, 193, crop=(15, 393, 204, 492))
    b.arrow(1, 70, 495, 89, 565)
    b.arrow(2, 157, 650, 199, 578)
    b.arrow(3, 64, 650, 68, 616)
    b.steps(506, [
        ("Film wählen",
         "Wähle bei film negative für Schwarzweissfilm black-and-white, für Farbnegative colour."),
        ("Filmbasis messen",
         "Bei Farbnegativen gleicht die Automatik die orange Maske aus. Zum Nachmessen klicke auf base, dann auf den klaren Filmrand."),
        ("Apply drücken",
         "Mimizan stellt Kontrast und Zeit ein. Für Farbe wählst du im Enlarger Plate. Nach dem Zuschneiden misst du mit measure neu."),
    ], x=255, w=R - 255, gap=18)
    b.note("Zurück zur Digitalkamera",
           "Die Filmart bleibt für weitere Aufnahmen der Rolle aktiv. Wenn du eine normale Digitalaufnahme öffnest, "
           "prüfe film negative. Stelle es bei Bedarf wieder auf no und drücke Apply.", True)


def tools():
    chapter(7, "Den Ausschnitt bestimmen", "Der abgedunkelte Teil ausserhalb des Rahmens fällt beim Export weg.")
    b.picture("rahmen", L, 135)
    b.picture("ausschnitt", L, 174, FULL)
    b.arrow(1, 415, 201, 445, 162)
    b.arrow(2, 125, 206, 158, 226)
    b.picture("anwenden", 349, 506, 202)
    b.arrow(3, 443, 474, 480, 504)
    b.caption(L, 519, "Entwurf   /   8 × 10 im Querformat")
    b.steps(554, [
        ("Crop öffnen und bei Bedarf geraderichten",
         "Wähle Straighten und ziehe eine Linie am Horizont oder an einer senkrechten Hauskante entlang. Das Bild richtet sich danach aus."),
        ("Den Rahmen setzen",
         "Wähle unter Sheet ein Seitenverhältnis. Ziehe an einer Ecke, um den Rahmen zu verkleinern. Ziehe im Rahmen, um ihn zu verschieben."),
        ("Den Ausschnitt übernehmen",
         "Klicke auf Apply crop oder drücke Enter. Esc verwirft den Entwurf."),
    ], gap=17)
    b.note("8 × 10 ist hier eine Form, keine Bestellung",
           "Der Rahmen legt das Verhältnis der Seiten fest, noch nicht die Grösse des Papiers. "
           "Stelle das Blatt später unter Print ein. Nach dem Geraderichten lohnt sich ein Blick auf alle vier Ecken.")

    chapter(8, "Licht an einer Stelle ändern", "Abwedeln macht einen Teil des Abzugs heller. Nachbelichten macht ihn dunkler.")
    b.picture("pinsel", L, 132)
    b.picture("hand", L, 186, 297)
    b.arrow(1, 136, 208, 187, 239)
    b.arrow(2, 86, 321, 177, 301)
    b.arrow(3, 245, 399, 204, 379)
    b.steps(203, [
        ("Form", "Ziehe an einem runden Punkt, um das Oval deiner Bildstelle anzupassen."),
        ("Belichtung", "Ziehe die Zahl in der Mitte nach oben oder unten. Plus macht dunkler, Minus heller."),
        ("Übergang", "Ziehe am kleinen Quadrat. Je breiter die weiche Zone, desto weniger fällt der Rand auf."),
    ], x=361, w=190, gap=24, stop=465)
    b.text(L, 479, "Übung: Eine helle Ecke zurücknehmen", 19, "Serif")
    b.steps(511, [
        ("Zuerst die Form einstellen",
         "Wähle Dodge & burn, dann Hand und Shape. «Brush» ist nur die Überschrift. Probiere +0,25 mit both. Im Modus Shape ändert sich das Bild noch nicht."),
        ("Dann die Stelle nachbelichten",
         "Wähle Paint oder drücke Enter. Streiche kurz über die helle Ecke. Nimm die Hand weg und schau auf das ganze Bild. Zieht die Ecke noch immer den Blick an?"),
        ("Die Wirkung prüfen",
         "Strg+Z nimmt den letzten Strich zurück. Esc bringt dich zu Shape, noch einmal Esc beendet das Werkzeug. Für einen geraden Übergang kannst du statt Hand die Option Card wählen."),
    ], gap=20)
    b.note("Wann hilft Abwedeln?",
           "Ist zum Beispiel ein Gesicht im Schatten zu dunkel, probiere einen kleinen negativen Wert. "
           "Bleibt die ganze Aufnahme zu dunkel, verwende besser den Graukeil im Enlarger.")

    chapter(9, "Staub und Kratzer entfernen", "Mit Spotting bestimmst du die Stelle. Mimizan nutzt die Struktur aus der Nachbarschaft.")
    b.picture("retusche", L, 145, 300)
    b.para(L, 203, "Zoome zuerst mit dem Mausrad ins Bild. Schalte dann Spotting ein. "
           "Halte die Leertaste gedrückt und ziehe, um die nächste Stelle zu suchen.", 301)
    b.picture("ring", 376, 132, 175)
    b.caption(376, 257, "Der Ring ist hier zur Illustration sehr gross eingestellt (103 px).", 175)
    b.pair(289, "shelter-detail", "spot-detail", "Vorher   /   Heller Punkt im Himmel", "Nachher   /   Ein Klick mit 14 px", 144)
    b.caption(L, 467, "Stark vergrössert: derselbe Ausschnitt des Filmscans von Seite 9, jeweils 44 × 26 Bildpunkte.")
    b.steps(499, [
        ("Den Ring knapp anpassen",
         "Halte Shift gedrückt und drehe am Mausrad, bis der Ring den Fleck samt Saum knapp umfasst. Bei 14 bis 42 px (Standard: 24 px) nutzt ein einzelner Klick den 28C-Pinsel."),
        ("Punkt oder Linie?",
         "Klicke einmal in die Mitte eines Staubkorns. Ziehe bei einem Haar oder einem feinen Kratzer den Ring an der Spur entlang. Arbeite an Kanten in kurzen Abschnitten."),
        ("Kontrollieren und korrigieren",
         "Show spots zeigt die bearbeiteten Stellen. Mit Alt und Klick entfernst du eine Reparatur. "
         "Zum Ändern der Grösse kannst du mit neuem Durchmesser auf denselben Pixel klicken."),
    ], gap=22)
    b.note("Bei einem digitalen Foto",
           "Auch einen einzelnen hellen Sensorpunkt kannst du so entfernen. Prüfe vorher, ob es wirklich ein Fehler ist. "
           "Ein Reflex im Auge oder ein Stern ist schnell mit einem defekten Pixel verwechselt.", True)


def printing():
    chapter(10, "Ein Blatt für den Druck vorbereiten", "Beispiel: Du möchtest ein Foto im Querformat auf einem A3-Blatt mit weissem Rand.")
    b.picture("gui-darkroom", L, 133, 221, crop=(814, 54, 1014, 415))
    b.arrow(1, 284, 181, 223, 201)
    b.arrow(2, 284, 249, 203, 232)
    b.arrow(3, 284, 421, 255, 421)
    b.steps(149, [
        ("Blattgrösse", "Öffne Print mit 3. Wähle cm und aktiviere free. Gib für A3 die Seiten 42 und 29,7 cm ein. "
         "Ohne free folgt die zweite Seite dem Bildverhältnis."),
        ("Auflösung und Rand", "Nimm die vom Labor verlangte Auflösung, etwa 300 dpi. Stelle border auf 10 mm und black auf 0 mm. "
         "So erhältst du einen weissen Rand ohne schwarze Linie um das Foto."),
        ("Druckdetail", "Ziehe im kleinen Bild, bis du ein feines Detail siehst. Vergleiche high-pass aus und ein. "
         "Wenn Kanten helle Säume bekommen, reduziere amount."),
    ], x=306, w=R - 306, gap=29, stop=566)
    b.caption(L, 549, "Ausgangsstellung ohne Rand.", 221)
    b.text(L, 622, "Warum ist der Rand nicht überall gleich?", 19, "Serif")
    b.para(L, 647, "Ein Foto im Verhältnis 3:2 ist etwas breiter als A3. Mimizan passt es vollständig auf das Blatt ein. "
           "Bei 10 mm Mindestrand bleiben oben und unten etwa 15 mm Weiss. Für gleich breite Ränder muss der Ausschnitt zur Fläche innerhalb des Rands passen.")
    b.note("Nicht mit dem Bildschirmzoom verwechseln",
           "Die Schaltfläche 1:1 unter size setzt das Blatt auf die Bildpixel zurück, ohne Skalierung und ohne Rand. "
           "A3 mit 300 dpi ergibt dagegen rund 4961 × 3508 Pixel für das ganze Blatt.", True)

    chapter(11, "Die fertige Datei exportieren", "Print erzeugt eine Bilddatei, die du an ein Fotolabor schicken kannst.")
    b.picture("gui-darkroom", L, 132, 247, crop=(817, 59, 1012, 101))
    b.picture("gui-darkroom", 305, 132, 246, crop=(817, 574, 1012, 617))
    b.caption(L, 202, "Oben: Dateityp und Farbraum.", HALF)
    b.caption(305, 202, "Unten: der orange Exportknopf.", HALF)
    b.text(L, 245, "Welches Format brauche ich?", 21, "Serif")
    for i, (kind, use, reason) in enumerate([
        ("JPEG", "Weitergeben oder bestellen",
         "Kompakt und fast überall lesbar. Für einen ersten Farbabzug ist JPEG mit sRGB ein guter Ausgangspunkt."),
        ("TIFF 8 bit", "Wenn das Labor 8 Bit verlangt",
         "Eine grössere Datei ohne JPEG-Kompression. Frage beim Labor nach dem gewünschten Farbprofil."),
        ("TIFF 16 bit", "Archiv oder weitere Bearbeitung",
         "Bewahrt die feinsten Tonwertabstufungen. Die Datei braucht mehr Platz und nicht jedes Labor nimmt sie an."),
    ]):
        y = 281 + 80 * i
        b.line(L, y - 17, R, y - 17)
        b.text(L, y + 3, kind, 13, "Bold", RUST)
        b.step(None, y, use, reason, 182, R - 182)
    b.line(L, 505, R, 505)
    b.steps(535, [
        ("Die Vorgaben einstellen",
         "Wähle oben unter file dein Format. Für Schwarzweiss ist grey eine Graustufendatei. "
         "Verlangt der Anbieter RGB, wähle die RGB-Ausgabe. Der Abzug bleibt schwarzweiss."),
        ("Export anklicken und einen neuen Dateinamen wählen",
         "Zum Beispiel Heide_A3.jpg. Verwende den orangefarbenen Knopf Export, nicht Negative… darunter. Öffne die gespeicherte Datei zur Kontrolle."),
        ("Im Bestellfenster des Labors nachsehen",
         "Prüfe Format und Rand. Wenn du den fertigen Abzug genau so behalten möchtest, deaktiviere automatische Bildoptimierung und zusätzlichen Beschnitt."),
    ], gap=19)
    b.note("Was du aufbewahren solltest",
           "Das exportierte Bild enthält ein Farbprofil. Zum späteren Ändern von Zuschnitt, Retusche oder Belichtung "
           "öffnest du wieder das RAW mit seinem Rezept. Bewahre beides zusätzlich zur Druckdatei auf.")


def batch():
    chapter(12, "Eine Serie entwickeln", "Gleiches Licht, gleiche Rolle? Übertrage die Einstellungen eines Bildes auf die anderen.")
    b.picture("serie", L, 141, 278)
    b.text(341, 155, "Vor dem Bestätigen", 17, "Serif")
    b.para(341, 177, "Im Beispiel ist «01 Heath.CR2» die Vorlage. Prüfe den Namen und die Zahl der Zielbilder. "
           "Cancel bricht ab.", R - 341)
    b.steps(280, [
        ("Das Vorbild kopieren",
         "Öffne deine beste Aufnahme, entwickle sie und drücke C ohne Strg. Mimizan merkt sich unter anderem Filter, Kontrast, Belichtungszeit und Lampen."),
        ("Auf die Auswahl übertragen",
         "Drücke G, markiere die Zielbilder und drücke V. Wenn du nur einzelne Einstellungen übernehmen möchtest, nimm Shift+V. Bestätige mit Paste look."),
        ("Die Bilder einzeln prüfen",
         "Der Zuschnitt, die Staubretusche und die lokalen Belichtungen bleiben bei jedem Bild. "
         "Prüfe die hellste und die dunkelste Aufnahme, bevor du die ganze Serie exportierst."),
    ], gap=22, stop=487)
    b.picture("export", L, 514, 273)
    b.text(338, 533, "Eine Datei pro Bild", 17, "Serif")
    b.para(338, 555, "Klicke im Kontaktbogen auf Export… und wähle JPEG oder TIFF. "
           "Gib unter Subfolder den Zielordner an. Limit long edge begrenzt die lange Seite für kleinere Kopien. "
           "Vorhandene Dateien werden übersprungen.", R - 338, 10.7, 14.7)
    b.caption(L, 679, "Im Dialog ist JPEG aktiv. «Contact sheet · JPEG» würde stattdessen einen einzigen Bogen erzeugen.")
    b.note("Das Einfügen schreibt Rezepte",
           "Im Kontaktbogen nimmt Strg+Z die letzte Serienübertragung dieser Sitzung zurück. "
           "Inzwischen geänderte Dateien bleiben unberührt. Probiere den Ablauf zuerst mit zwei Aufnahmen.", True)


def shortcuts():
    chapter(13, "Die wichtigsten Tastenkürzel", "Auf dem Mac verwendest du Cmd statt Strg. Shift ist die Umschalttaste.")
    groups = [
        ("In der Dunkelkammer", [
            ("B   /   G", "Filmstreifen einblenden oder Kontaktbogen öffnen"),
            ("1   /   2   /   3", "Negative, Enlarger oder Print ein- und ausblenden"),
            ("Tab   /   F1", "Alle Bereiche umschalten oder Kurzhilfe anzeigen"),
            ("P", "Monochrome und Plate wechseln, sofern verfügbar"),
            ("Strg+Z   /   Strg+Shift+Z", "Bearbeitung zurücknehmen oder wiederholen"),
            ("C   /   V", "Entwicklung kopieren oder einfügen, jeweils ohne Strg"),
        ]),
        ("Im Bild und an den Werkzeugen", [
            ("Mausrad", "Im Bild zoomen; über dem Graukeil Kontrast ändern"),
            ("Doppelklick ins Bild", "Zwischen Gesamtansicht und 1:1 wechseln, ohne Spotting"),
            ("Enter   /   Esc", "Bei Crop: übernehmen oder abbrechen"),
            ("Enter   /   Esc", "Bei Dodge & burn: malen oder zurück zur Pinselform"),
            ("Shift + Mausrad", "Bei Spotting: Durchmesser ändern"),
            ("Alt + Klick", "Bei Spotting: eine Reparatur entfernen"),
        ]),
        ("Im Kontaktbogen", [
            ("G   /   Enter", "Zurück zur Dunkelkammer oder ein gewähltes Bild öffnen"),
            ("P   /   1 bis 5   /   0", "Favorit umschalten, Sterne setzen oder Sterne entfernen"),
            ("Strg+A   /   Esc", "Alle Treffer auswählen oder die Auswahl aufheben"),
            ("Strg + Mausrad", "Grösse der Miniaturen ändern"),
            ("Shift+V", "Festlegen, welche Einstellungen eingefügt werden"),
            ("Strg+Z", "Die letzte Serienübertragung der Sitzung zurücknehmen"),
        ]),
    ]
    for i, (title, rows) in enumerate(groups):
        y = 150 + 191 * i
        b.text(L, y, title, 18, "Serif")
        for j, (key, detail) in enumerate(rows):
            base = y + 28 + 23.5 * j
            b.line(L, base - 15, R, base - 15)
            b.text(L, base, key, 10.2, "Bold", RUST)
            b.text(203, base, detail, 10.3)
    b.note("Eine Taste, zwei Bedeutungen",
           "P macht in der Dunkelkammer aus einem Farbbild einen Schwarzweissabzug. Im Kontaktbogen setzt es einen roten Kreis. "
           "Falls eine Taste nicht reagiert, klicke zuerst aus dem Such- oder Zahlenfeld heraus.")


def help_pages():
    chapter(14, "Wenn etwas nicht klappt", "Prüfe zuerst, in welcher Ansicht du bist und welches Werkzeug gerade aktiv ist.")
    b.picture("gui-darkroom", L, 138, 354, crop=(3, 0, 228, 42))
    b.text(416, 161, "Wo bin ich?", 16, "Serif")
    b.caption(416, 181, "Die obere Leiste der Dunkelkammer.", 132)
    items = [
        ("Ich sehe keine Regler mehr.",
         "Im Kontaktbogen bringt G dich zurück. In der Dunkelkammer blendet Tab die drei Bereiche ein oder aus. Drücke 2 für den Vergrösserer, 3 für den Druck."),
        ("Meine Fuji-Datei heisst plötzlich DNG.",
         "Beim ersten Öffnen eines X-Trans-RAF rechnet Mimizan länger. Es speichert daneben ein verlustfreies 16-Bit-DNG. "
         "Ein erkanntes Paar erscheint nur einmal. Halte die Maus über das DNG, um den RAF-Namen zu sehen. Das Original bleibt erhalten."),
        ("Die Vorschauen fangen wieder an.",
         "Der Zähler gilt für die sichtbaren Bilder. Wenn du weiterblätterst, kommen neue dazu. "
         "Stop bricht die Berechnung ab. Bei einem Fehler zeigt die Maus über dem Bild den Grund. Versuche es danach mit Retry."),
        ("Ein Kamerabild sieht wie ein Negativ aus.",
         "Im Kontaktbogen prüfst du den Schalter negative. In der Dunkelkammer prüfst du unter Negative und Development, ob film negative auf no steht. Bestätige eine Änderung mit Apply."),
        ("Der Export wartet nach der Retusche.",
         "Mimizan wartet auf die letzte Reparatur. Wird ein Fehler angezeigt, wähle in Spotting die Option Retry oder nimm den letzten Strich mit Strg+Z zurück. Exportiere danach erneut."),
    ]
    y = 245
    for title, detail in items:
        b.line(L, y - 17, R, y - 17)
        y = b.step(None, y, title, detail) + 34
    assert y - 34 < 690
    b.note("Zwei Dateien mit demselben Namen?",
           "Ein fremdes DNG oder ein nicht eindeutig erkanntes Paar darf getrennt erscheinen. "
           "Lösche deshalb weder das RAF noch das DNG. Das bestätigte Paar verwendet ein gemeinsames Rezept.", True)

    chapter(14, "Einstellungen sicher prüfen", "Diese Schritte sind optional. Probiere immer nur eine Änderung und behalte die Sicherung.", 1)
    b.text(L, 154, "Betrifft es nur ein Foto?", 20, "Serif")
    b.steps(189, [
        ("Mimizan schliessen",
         "Speichere zuerst deine Arbeit. Öffne dann im Dateimanager den Ordner mit dem RAW. Lass dir die vollständigen Dateinamen einschliesslich der Endungen anzeigen."),
        ("Nur das Rezept umbenennen",
         "Hänge an das passende Rezept .bak an. Wähle einen noch freien Namen. Das RAW, ein mögliches DNG und fertige Abzüge bleiben unberührt."),
    ], gap=25, stop=305)
    b.rect(L, 320, FULL, 55, "#F4F2EC")
    b.text(L + 14, 342, "Bisher", 10, "Bold", GREY)
    b.text(L + 14, 361, "Sicherung", 10, "Bold", RUST)
    b.text(161, 342, "01 Heath.recipe.json")
    b.text(161, 361, "01 Heath.recipe.json.bak", 11, "Bold")
    b.step(3, 404, "Bild neu öffnen",
           "Ohne das Rezept fehlen deine bisherigen Bearbeitungen in der Ansicht. Prüfe, ob der Fehler noch auftritt. Stelle danach die Sicherung wie unten beschrieben wieder her.")
    b.text(L, 481, "Betrifft es das ganze Programm?", 20, "Serif")
    b.para(L, 507, "Teste getrennt davon die Programmeinstellungen. Beende Mimizan und benenne gui.json vorübergehend in gui.json.bak um. "
           "Dabei können auch Favoriten und Sterne vorübergehend fehlen. Die üblichen Speicherorte sind:")
    for y, os, path in [(568, "Windows", r"%APPDATA%\mimizan\gui.json"),
                        (588, "Linux und macOS", "~/.config/mimizan/gui.json")]:
        b.text(L, y, os, 10, "Bold")
        b.text(177, y, path, 10.7)
    b.caption(L, 607, "Bei Store-Versionen kann die Datei im eigenen Datenbereich der App liegen.")
    b.text(L, 645, "Fehler auf GitHub melden   ›", 12, "Bold", TEAL)
    b.link(L, 629, 212, 21, "https://github.com/Draganito/mimizan/issues")
    b.para(L, 664, "Nenne Version, Betriebssystem, Schritte, erwartetes und tatsächliches Ergebnis. "
           "Schreibe dazu, ob der Test geholfen hat und welche Datei du umbenannt hast.", size=10.6)
    b.note("So holst du deine Bearbeitung zurück",
           "Schliesse Mimizan. Benenne eine inzwischen neu angelegte Datei zuerst anders, damit du sie nicht überschreibst. "
           "Entferne erst dann das angehängte .bak von deiner Sicherung und öffne das Bild erneut.", True)


def checklist():
    b.page("ZUM MITNEHMEN", "Mein erster Abzug", "Prüfe vor der Bestellung jeden Punkt. Ein Klick bringt dich zur passenden Seite.")
    b.picture("shelter", L, 135, FULL, 242)
    for j, (label, p) in enumerate([
        ("Kamera-RAW oder Filmnegativ richtig eingestellt?", 10),
        ("Helligkeit und Kontrast am ganzen Bild beurteilt?", 7),
        ("Horizont, Ausrichtung und Bildränder kontrolliert?", 11),
        ("Staubstellen bei hoher Vergrösserung geprüft?", 13),
        ("Blattgrösse, Rand, Auflösung und Schärfung passend?", 14),
        ("Dateityp und Farbprofil mit dem Labor abgestimmt?", 15),
        ("Exportierte Datei geöffnet und das Rezept gesichert?", 4),
    ]):
        y = 416 + 33 * j
        b.rect(L, y - 10, 11, 11, GREY)
        b.rect(L + 1, y - 9, 9, 9, WHITE)
        b.text(L + 26, y, label, 11)
        b.text(R, y, f"S. {p}", 10, "Bold", TEAL, "right")
        b.link(L, y - 17, FULL, 28, p)
    b.line(L, 648, R, 648)
    b.text(L, 681, "Mimizan Lab", 20, "Serif")
    b.text(L, 704, "Digitale Dunkelkammer von Dragan Bojovic   ·   Desktop 0.99.42", 10, "Bold")
    b.caption(L, 726, "Titelbild: «Heather in the morning mist», andabata, CC0. Filmbeispiel: «Shelter», Plustek OpticFilm 8100, "
              "CC0. Die Abbildungen zeigen Mimizan Lab und Ausschnitte seiner Abzüge. Menüs und Dateipfade können je nach System abweichen.")
    b.text(L, 774, "github.com/Draganito/mimizan", 10, "Bold", TEAL)
    b.link(L, 758, 195, 23, "https://github.com/Draganito/mimizan")


if __name__ == "__main__":
    cover()
    start()
    contact()
    enlarger()
    film()
    tools()
    printing()
    batch()
    shortcuts()
    help_pages()
    checklist()
    b.save()
