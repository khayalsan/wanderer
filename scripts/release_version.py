"""Validate synchronized app versions and extract one exact changelog section."""
import json
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SEMVER = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"


def read_json(name):
    return json.loads((ROOT / name).read_text(encoding="utf-8"))


def read_toml(name):
    return tomllib.loads((ROOT / name).read_text(encoding="utf-8"))


def main():
    version = read_json("package.json")["version"]
    if re.fullmatch(SEMVER, version) is None:
        raise SystemExit("Expected major.minor.patch")
    npm_lock = read_json("package-lock.json")
    versions = {
        "package-lock.json": npm_lock["version"],
        "package-lock.json root": npm_lock["packages"][""]["version"],
        "Cargo.toml": read_toml("src-tauri/Cargo.toml")["package"]["version"],
        "Cargo.lock": next(p["version"] for p in read_toml("src-tauri/Cargo.lock")["package"] if p["name"] == "wanderer"),
        "tauri.conf.json": read_json("src-tauri/tauri.conf.json")["version"],
    }
    for name, value in versions.items():
        if value != version:
            raise SystemExit(f"{name}: expected {version}, got {value}")
    log = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    sections = list(re.finditer(r"^## .*$", log, flags=re.MULTILINE))
    matching = [i for i, s in enumerate(sections) if re.fullmatch(r"## \[" + re.escape(version) + r"\] - \d{4}-\d{2}-\d{2}", s.group())]
    if len(matching) != 1:
        raise SystemExit(f"Add one dated changelog section for {version}")
    i = matching[0]
    notes = log[sections[i].end(): sections[i + 1].start() if i + 1 < len(sections) else len(log)].strip()
    if not notes:
        raise SystemExit(f"Changelog for {version} is empty")
    import argparse
    parser = argparse.ArgumentParser()
    parser.add_argument("--notes", type=Path)
    args = parser.parse_args()
    if args.notes is not None:
        args.notes.write_text(notes + "\n", encoding="utf-8")
    print(version)


if __name__ == "__main__":
    main()
