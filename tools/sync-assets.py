#!/usr/bin/env python3
"""Vendor the references' runtime files into the repo.

The references are not submodules: `tools/refs.py fetch` checks them out on
demand into the git-ignored `ref/` directories at the revs pinned in `refs.json`,
and this script fetches them before copying. `cargo test --workspace` must pass
without those checkouts, so the files the tests read live in the tree:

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

Re-run after `python3 tools/refs.py bump ...`. `--check` copies nothing and exits 1
when the vendored copies differ from the refs, which is what CI wants. Anything
else in those trees is deleted first, except a README.md the script does not own,
so stale files cannot linger.
"""
import argparse
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import refs  # noqa: E402  (same directory; `refs.py` owns refs.json and the checkouts)

# game directory -> (refs.json key, vendored tree)
GAMES = {
    "poe1": ("apt", "assets/poe1"),
    "poe2": ("ee2", "assets/poe2"),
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


def upstream(key):
    """Fetch the reference at its pinned rev; return its url and that rev."""
    dest = refs.fetch(key)
    ref = refs.load()[key]
    sha = refs.git("rev-parse", "HEAD", cwd=dest).stdout.strip()
    if sha != ref["rev"]:
        raise SystemExit(f"ref/{key} is at {sha}, not the pinned {ref['rev']} in refs.json")
    return ref["url"], sha


def plan():
    """What the vendored trees should contain: path -> source file, path -> bytes."""
    copies = {}
    generated = {}
    for game, (key, dest) in GAMES.items():
        url, sha = upstream(key)
        src = refs.checkout(key)
        public = f"ref/{key}/renderer/public"
        names = (
            *(f"data/en/{name}" for name in DATA_FILES),
            ICON,
            *(f"images/{name}" for name in IMAGES[game]),
        )
        for path in names:
            source = src / "renderer" / "public" / path
            if not source.is_file():
                raise SystemExit(f"{public}/{path} is missing; the allowlist in this script names it")
            copies[f"{dest}/{path}"] = source
        copies[f"{dest}/LICENSE"] = src / "LICENSE"
        generated[f"{dest}/SOURCE"] = f"{url} {sha}\n".encode()
    key = GAMES["poe2"][0]
    url, sha = upstream(key)
    src = refs.checkout(key)
    for path in EE2_SPECS:
        copies[f"{SPECS_TREE}/{path}"] = src / "renderer/specs" / path
    copies[f"{SPECS_TREE}/LICENSE"] = src / "LICENSE"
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
