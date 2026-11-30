#!/usr/bin/env python3
"""Vendor the references' runtime files into the repo.

`cargo test --workspace` must pass without the `ref/` submodules checked out, so
the files the tests read live in the tree:

  ref/apt/renderer/public/  -> assets/poe1/                      (+ LICENSE, SOURCE)
  ref/ee2/renderer/public/  -> assets/poe2/                      (+ LICENSE, SOURCE)
  ref/ee2/renderer/specs/   -> rust/crates/poe2/testdata/ee2-specs/ (+ LICENSE, SOURCE)

Only an allowlist per game is copied (see the constants below), not the whole of
`renderer/public`: English data (the app hard-codes `en`), `icon.png`, and the
images the Rust code draws. The three specs files are EE2's snapshots of
`/api/trade2/data/*` and its fetch responses, which the Rust tests load directly;
the rest of specs/ is TypeScript test code the golden harness runs from ref/. The
layout under assets/ is the one the release package ships, and the game crates
read it in development too.

Re-run after moving a reference (`ref:apt:latest`, `ref:ee2:release`). `--check`
copies nothing and exits 1 when the vendored copies differ from the refs, which
is what CI wants. Anything else in those trees is deleted first, except a
README.md the script does not own, so stale files cannot linger.
"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# game directory -> (reference checkout, vendored tree)
GAMES = {
    "poe1": ("ref/apt", "assets/poe1"),
    "poe2": ("ref/ee2", "assets/poe2"),
}

# What the Rust code reads from `renderer/public`, per game. English only: the app
# hard-codes `en` (PLAN.md, "Languages"), so the other language directories and the
# data files nothing loads yet (`item-drop.json(c)`, `patrons.json`, `remnants.json`,
# PoE2's `th/`) are not vendored. Add a name here when the code starts using a new
# file.
DATA_FILES = ("client_strings.js", "items.ndjson", "stats.ndjson", "app_i18n.json")
ICON = "icon.png"
INFLUENCES = ("Crusader", "Elder", "Hunter", "Redeemer", "Shaper", "Warlord")
IMAGES = {
    "poe1": (
        "chaos.png",
        "divine.png",
        "dust.png",
        "exa.png",
        "increased.png",
        "ReflectingMist.png",
        "VolatileVaalOrb.png",
        "maven-witness.png",
        "stash.png",
        "wisdom.png",
        "syndicate.jpg",
        *(f"influence-{name}.png" for name in INFLUENCES),
    ),
    "poe2": (
        "404.png",
        "annul.png",
        "chaos.png",
        "divine.png",
        "exa.png",
        "syndicate.jpg",
        "augments/empty-socket.png",
        "augments/rune.png",
        *(f"influence-{name}.png" for name in INFLUENCES),
    ),
}

# EE2's trade-data snapshots and fetch responses the Rust tests read verbatim.
EE2_SPECS = ("data/items.json", "data/stats.json", "docs/fetchResponses.json")
SPECS_TREE = "rust/crates/poe2/testdata/ee2-specs"

# The trees this script owns. A README.md in one of them is documentation, not a copy.
TREES = (*(dest for _, dest in GAMES.values()), SPECS_TREE)


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def upstream(ref):
    """The reference's remote URL (from .gitmodules) and the checkout's commit."""
    if not (ROOT / ref / "renderer" / "public").is_dir():
        raise SystemExit(f"{ref} is not checked out; run `git submodule update --init {ref}`")
    url = git("config", "-f", ".gitmodules", "--get", f"submodule.{ref}.url").strip()
    sha = git("-C", ref, "rev-parse", "HEAD").strip()
    return url, sha


def plan():
    """What the vendored trees should contain: path -> source file, path -> bytes."""
    copies = {}
    generated = {}
    for game, (ref, dest) in GAMES.items():
        url, sha = upstream(ref)
        public = f"{ref}/renderer/public"
        names = (
            *(f"data/en/{name}" for name in DATA_FILES),
            ICON,
            *(f"images/{name}" for name in IMAGES[game]),
        )
        for path in names:
            source = ROOT / ref / "renderer" / "public" / path
            if not source.is_file():
                raise SystemExit(f"{public}/{path} is missing; the allowlist in this script names it")
            copies[f"{dest}/{path}"] = source
        copies[f"{dest}/LICENSE"] = ROOT / ref / "LICENSE"
        generated[f"{dest}/SOURCE"] = f"{url} {sha}\n".encode()
    ref = GAMES["poe2"][0]
    url, sha = upstream(ref)
    for path in EE2_SPECS:
        copies[f"{SPECS_TREE}/{path}"] = ROOT / ref / "renderer/specs" / path
    copies[f"{SPECS_TREE}/LICENSE"] = ROOT / ref / "LICENSE"
    generated[f"{SPECS_TREE}/SOURCE"] = f"{url} {sha}\n".encode()
    return copies, generated


def vendored_files(tree):
    """Every file the script manages in a tree, as repo-relative paths."""
    root = ROOT / tree
    if not root.is_dir():
        return set()
    return {str(p.relative_to(ROOT)) for p in root.rglob("*") if p.is_file() and p.name != "README.md"}


def check(copies, generated):
    problems = []
    for path in sorted(copies):
        dest = ROOT / path
        if not dest.exists():
            problems.append(f"missing: {path}")
        elif dest.read_bytes() != copies[path].read_bytes():
            problems.append(f"differs: {path}")
    for path in sorted(generated):
        dest = ROOT / path
        if not dest.exists():
            problems.append(f"missing: {path}")
        elif dest.read_bytes() != generated[path]:
            problems.append(f"differs: {path}")
    expected = set(copies) | set(generated)
    for tree in TREES:
        problems.extend(f"extra: {path}" for path in sorted(vendored_files(tree) - expected))
    if problems:
        print("\n".join(problems), file=sys.stderr)
        raise SystemExit(1)
    print("vendored assets match the references")


def sync(copies, generated):
    expected = set(copies) | set(generated)
    for tree in TREES:
        for path in sorted(vendored_files(tree) - expected):
            (ROOT / path).unlink()
            print(f"removed {path}")
    for path, src in copies.items():
        write(path, src.read_bytes())
    for path, data in generated.items():
        write(path, data)
    # Removal can leave a directory that only held stale files.
    for tree in TREES:
        for dirpath, _, _ in os.walk(ROOT / tree, topdown=False):
            path = Path(dirpath)
            if path != ROOT / tree and not any(path.iterdir()):
                path.rmdir()


def write(path, data):
    dest = ROOT / path
    if dest.exists() and dest.read_bytes() == data:
        return
    meta = "updated" if dest.exists() else "wrote"
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(data)
    print(f"{meta} {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="report differences instead of copying")
    args = parser.parse_args()
    copies, generated = plan()
    if args.check:
        check(copies, generated)
    else:
        sync(copies, generated)


if __name__ == "__main__":
    main()
