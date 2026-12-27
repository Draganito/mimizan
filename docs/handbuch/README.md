# From RAW to Print · Vom RAW zum Abzug

[English handbook](../Mimizan-Lab-Handbook-EN.pdf) · [Deutsches Handbuch](../Mimizan-Lab-Handbuch-DE.pdf) · Mimizan Lab Desktop 0.99.42

## Building the PDFs · PDFs neu erstellen

From the repository root on Linux, use Python 3.12, Fontconfig (`fc-match`)
and the TrueType fonts Inter (Regular and Bold) and Liberation Serif (Regular
and Italic). Each build replaces only the selected PDF. The default is German.
Edit the text in `en.toml` or `de.toml`. The layout and images are shared.
No RAW files or Mimizan installation are needed.

Benötigt werden Python 3.12, Fontconfig (`fc-match`) sowie die TrueType-Schriften
Inter (Regular und Bold) und Liberation Serif (Regular und Italic). Im Stammordner
des Projekts unter Linux:

```sh
python3 -m venv /tmp/mimizan-handbuch
/tmp/mimizan-handbuch/bin/python -m pip install Pillow==13.0.0 reportlab==5.2.0
/tmp/mimizan-handbuch/bin/python docs/handbuch/build.py en
/tmp/mimizan-handbuch/bin/python docs/handbuch/build.py de
```

Das Skript ersetzt nur das gewählte PDF (ohne Angabe: Deutsch). Es braucht
weder das Programm noch die RAW-Dateien. Die Texte stehen in `de.toml` und
`en.toml`, die gemeinsame Seitenfolge und die Pfeilpositionen in `build.py`,
die Satzfunktionen in `layout.py`. Alle Masse sind in Punkten
ab der linken oberen Ecke angegeben. Die Ausschnitte der drei `docs/gui-*.png`
beziehen sich auf ein Fenster von 1024 × 640 logischen Pixeln.

`bilder/` enthält die übrigen Bildschirmdetails und Fotobeispiele. Die beiden
PNG-Dateien mit der Endung `-detail.png` zeigen denselben 44 × 26 Pixel grossen
Ausschnitt aus «Shelter» vor und nach der Retusche. Die Bildnachweise stehen
auf Seite 20. Nach Änderungen die Pfeile, das verlinkte Inhaltsverzeichnis
und die Seitenverweise der Checkliste im fertigen PDF prüfen.
