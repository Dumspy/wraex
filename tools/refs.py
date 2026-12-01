#!/usr/bin/env python3
"""Fetch the pinned reference checkouts named in refs.json.

The TypeScript apps this repo ports (`ref/apt`, Awakened PoE Trade; `ref/ee2`,
Exiled Exchange 2) are not submodules: refs.json holds each remote and the exact
rev, and this script makes `ref/<name>` a shallow checkout of it. The directories
are git-ignored, so a fresh clone fetches what it needs and `cargo test` never
waits for them.

  python3 tools/refs.py fetch [name ...]        materialise the pinned revs
  python3 tools/refs.py bump apt                move to the tip of its branch
  python3 tools/refs.py bump ee2 --tag v0.16.4  move to a release tag
  python3 tools/refs.py rev <name>              print the pinned rev

After a bump, re-run `python3 tools/sync-assets.py` to re-vendor the files the
tests read.
"""
import argparse
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REFS = ROOT / "refs.json"


def load():
    """refs.json as a dict: reference name -> {url, branch|tag, rev}."""
    return json.loads(REFS.read_text())


def entry(name, data=None):
    """One reference's entry, or a clear error naming the valid ones."""
    data = load() if data is None else data
    if name not in data:
        raise SystemExit(f"unknown reference {name!r}; known: {', '.join(sorted(data))}")
    return data[name]


def checkout(name):
    """Where the reference's working tree lives; git ignores it."""
    return ROOT / "ref" / name


def git(*args, cwd=None, quiet=False):
    """Run git and return the finished process; surface its stderr unless quiet."""
    result = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
    if result.returncode != 0 and not quiet:
        detail = result.stderr.strip() or result.stdout.strip() or f"exit {result.returncode}"
        raise SystemExit(f"git {' '.join(map(str, args))} failed: {detail}")
    return result


def out(*args, cwd=None):
    """Run git and return its trimmed stdout."""
    return git(*args, cwd=cwd).stdout.strip()


def head(dest):
    """The checkout's HEAD, or None when dest is missing or not a git checkout.

    git searches upward, so a plain directory under ref/ would otherwise resolve to
    this repo: only a checkout whose top level is dest itself counts.
    """
    if not Path(dest).is_dir():
        return None
    result = git("rev-parse", "--show-toplevel", "HEAD", cwd=dest, quiet=True)
    if result.returncode != 0:
        return None
    top, sha = result.stdout.split()
    return sha if Path(top).resolve() == Path(dest).resolve() else None


def remote(dest):
    """The checkout's origin URL, or None when there is no origin remote."""
    result = git("remote", "get-url", "origin", cwd=dest, quiet=True)
    return result.stdout.strip() if result.returncode == 0 else None


def label(dest):
    """A path as it reads from the repo root, e.g. ref/apt."""
    try:
        return str(Path(dest).relative_to(ROOT))
    except ValueError:
        return str(dest)


def fetch(name, dest=None):
    """Make `dest` (default `ref/<name>`) a shallow checkout of the pinned rev.

    Idempotent: a checkout already at the pinned rev is left alone. The references
    are read-only, so a checkout with tracked edits is never moved.
    """
    ref = entry(name)
    dest = Path(dest) if dest is not None else checkout(name)
    if head(dest) == ref["rev"]:
        return dest
    if dest.exists() and any(dest.iterdir()):
        if head(dest) is None:
            raise SystemExit(f"{label(dest)} exists but is not a git checkout; delete it and re-run")
        if out("status", "--porcelain", "--untracked-files=no", cwd=dest):
            raise SystemExit(f"{label(dest)} has local changes; the references are never edited")
    else:
        print(f"{label(dest)}: initialising")
        dest.mkdir(parents=True, exist_ok=True)
        git("init", "-q", cwd=dest)
    current = remote(dest)
    if current is None:
        print(f"{label(dest)}: adding remote {ref['url']}")
        git("remote", "add", "origin", ref["url"], cwd=dest)
    elif current != ref["url"]:
        print(f"{label(dest)}: remote {current} -> {ref['url']}")
        git("remote", "set-url", "origin", ref["url"], cwd=dest)
    print(f"{label(dest)}: fetching {ref['rev']}")
    git("fetch", "--depth", "1", "origin", ref["rev"], cwd=dest)
    git("checkout", "-q", "--detach", "FETCH_HEAD", cwd=dest)
    return dest


def rev(name):
    """The pinned rev from refs.json, without touching the checkout."""
    return entry(name)["rev"]


def resolve(name, ref, tag=None):
    """The remote's current rev for an entry's branch or a tag, without cloning."""
    if "branch" in ref:
        if tag is not None:
            raise SystemExit(f"{name} tracks branch {ref['branch']}; --tag is only for tag entries")
        pattern = f"refs/heads/{ref['branch']}"
    elif tag is not None:
        pattern = f"refs/tags/{tag}"
    else:
        raise SystemExit(f"{name} tracks release tags; pass --tag <tag>")
    peeled = f"{pattern}^{{}}"
    lines = [line.split() for line in out("ls-remote", ref["url"], pattern, peeled, cwd=ROOT).splitlines()]
    found = {refname: sha for sha, refname in lines}
    # An annotated tag's own line points at the tag object; its `^{}` line is the commit.
    for candidate in (peeled, pattern):
        if candidate in found:
            return found[candidate]
    raise SystemExit(f"{name}: {pattern} not found at {ref['url']}")


def bump(name, tag=None):
    """Move an entry to its upstream head, rewrite refs.json and fetch it."""
    data = load()
    ref = entry(name, data)
    old = ref["rev"]
    ref["rev"] = resolve(name, ref, tag)
    if tag is not None:
        ref["tag"] = tag
    REFS.write_text(json.dumps(data, indent=2) + "\n")
    print(f"{name}: {old} -> {ref['rev']}")
    return fetch(name)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    fetch_parser = commands.add_parser("fetch", help="check out the pinned revs")
    fetch_parser.add_argument("names", nargs="*", metavar="name", help="default: every reference")
    bump_parser = commands.add_parser("bump", help="move a reference to its upstream head")
    bump_parser.add_argument("name")
    bump_parser.add_argument("--tag", help="the release tag to move to (tag entries only)")
    rev_parser = commands.add_parser("rev", help="print a pinned rev")
    rev_parser.add_argument("name")
    args = parser.parse_args()
    if args.command == "fetch":
        for name in args.names or sorted(load()):
            fetch(name)
    elif args.command == "bump":
        bump(args.name, args.tag)
    else:
        print(rev(args.name))


if __name__ == "__main__":
    main()
