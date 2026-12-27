# Vom RAW zum Abzug

[Handbuch für Einsteiger herunterladen](../Mimizan-Lab-Handbuch-DE.pdf) · Mimizan Lab Desktop 0.99.42

## Das PDF neu erstellen

Benötigt werden Python 3.12, Fontconfig (`fc-match`) sowie die TrueType-Schriften
Inter (Regular und Bold) und Liberation Serif (Regular und Italic). Im Stammordner
des Projekts unter Linux:

```sh
python3 -m venv /tmp/mimizan-handbuch
/tmp/mimizan-handbuch/bin/python -m pip install Pillow==13.0.0 reportlab==5.2.0
/tmp/mimizan-handbuch/bin/python docs/handbuch/build.py
```

Das Skript ersetzt `docs/Mimizan-Lab-Handbuch-DE.pdf`. Es braucht weder das
Programm noch die RAW-Dateien. Texte, Seitenfolge und Pfeilpositionen stehen
in `build.py`, die Satzfunktionen in `layout.py`. Alle Masse sind in Punkten
ab der linken oberen Ecke angegeben. Die Ausschnitte der drei `docs/gui-*.png`
beziehen sich auf ein Fenster von 1024 × 640 logischen Pixeln.

`bilder/` enthält die übrigen Bildschirmdetails und Fotobeispiele. Die beiden
PNG-Dateien mit der Endung `-detail.png` zeigen denselben 44 × 26 Pixel grossen
Ausschnitt aus «Shelter» vor und nach der Retusche. Die Bildnachweise stehen
auf Seite 20. Nach Änderungen die Pfeile, das verlinkte Inhaltsverzeichnis
und die Seitenverweise der Checkliste im fertigen PDF prüfen.
