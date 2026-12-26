"""Verify the frozen bench archives; optionally reconstruct the 14 sample pairs."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile


LAB = Path(__file__).resolve().parent
ARCHIVE = LAB / "mimizan_labor_25.zip"
CHECKSUMS = {
    ARCHIVE: "5592263c2c4b3d45ed4d40b36b6654804694b39919bf47b7e1450295ead7ad6c",
    LAB / "mimizan_25_blindtest.zip": "7c8ac4ac800ef4956140c88c131ad33069514228b819f167264e8c0080ca8cff",
}


def verify():
    for path, expected in CHECKSUMS.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Unexpected checkpoint: {path.name}")
        with ZipFile(path) as archive:
            bad = archive.testzip()
            if bad is not None:
                raise ValueError(f"Damaged entry: {bad}")
        print(f"OK: {path.name}", flush=True)

    with ZipFile(ARCHIVE) as archive:
        for name, expected in json.loads(archive.read("lock25.json")).items():
            entry = name if name in archive.namelist() else "methodik/" + name
            if hashlib.sha256(archive.read(entry)).hexdigest() != expected:
                raise ValueError(f"Experiment differs from frozen selection: {entry}")


def replay():
    with tempfile.TemporaryDirectory() as directory:
        with ZipFile(ARCHIVE) as archive:
            archive.extractall(directory)
        # The archived probe uses assertions. Never inherit PYTHONOPTIMIZE.
        env = os.environ.copy()
        env.pop("PYTHONOPTIMIZE", None)
        subprocess.run(
            [sys.executable, "-B", "pruefen.py"], cwd=directory, env=env, check=True
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay", action="store_true", help="requires NumPy, SciPy and PyTorch")
    args = parser.parse_args()
    verify()
    if args.replay:
        replay()
