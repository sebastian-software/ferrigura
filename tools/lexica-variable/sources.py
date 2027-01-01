"""Fetch and verify the FontForge masters for the pinned Lexica release."""

import hashlib
import json
from pathlib import Path
from urllib.request import urlopen


HERE = Path(__file__).resolve().parent
FIXTURES = HERE.parents[1] / "crates/ferrigura-text/tests/fixtures/defaults/fonts"
REVISION = "198700e57554026460c7dfd547ac91d910b8b0f5"
BASE = f"https://raw.githubusercontent.com/jacobxperez/lexica-ultralegible/{REVISION}/sources"
MASTERS = {
    "Regular": "e2e913093b89dd378828553069a9313a4a16ea0da166ba7ddde566b3e3ea1787",
    "Bold": "4077a5f8ebeb27784e61025407ca52d199372f894187653004083a1aee2edbc5",
}


def verify(path, data, digest):
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"{path}: SHA-256 does not match the pinned Lexica source")


def prepare(directory):
    catalog = json.loads((HERE.parent / "font-catalog/lexica-1.0.0.json").read_bytes())
    family = catalog["families"][0]
    license_path = FIXTURES / "OFL-Lexica.txt"
    verify(license_path, license_path.read_bytes(), family["license"]["sha256"])
    for face in family["faces"]:
        if face["style"] == "normal":
            path = FIXTURES / Path(face["renderer"]["sourcePath"]).name
            verify(path, path.read_bytes(), face["renderer"]["sha256"])

    directory.mkdir(parents=True, exist_ok=True)
    for style, digest in MASTERS.items():
        path = directory / f"{style}.sfd"
        if path.exists():
            verify(path, path.read_bytes(), digest)
            continue
        with urlopen(f"{BASE}/LexicaUltralegible-{style}.sfd", timeout=30) as response:
            data = response.read()
        verify(path, data, digest)
        path.write_bytes(data)
