# AGENTS.md

Wraex is a Rust rewrite of two TypeScript Electron apps: Awakened PoE Trade (PoE1)
and Exiled Exchange 2 (PoE2). Read [PLAN.md](PLAN.md) before starting; it explains
the phases and why they are ordered the way they are.

## Ground rules

- **The TypeScript code is the spec.** `ref/apt` and `ref/ee2` are the two
  references. `refs.json` records each one's url, the branch or tag it tracks and the
  pinned rev; `python3 tools/refs.py fetch` checks those revs out shallow into the
  git-ignored `ref/`. Never edit them; their runtime data is copied into the tree
  only by `tools/sync-assets.py` (below). Produce fixtures from them
  (`tools/golden/`), and port until the Rust output matches. Paths like
  `ref/ee2/renderer/...` in comments mean the reference at the rev in `refs.json`.
- **Vendored copies are repo-owned.** `assets/poe1|poe2` and
  `rust/crates/poe2/testdata/ee2-specs` are byte copies of the reference files
  Wraex reads, named by the allowlist in `tools/sync-assets.py` (English data, the
  images the UI draws, `icon.png`; it is not all of `renderer/public`). Refresh them
  with `devenv tasks run assets:sync` after a reference bump (it fetches the
  references itself; `python3 tools/sync-assets.py --check` proves they match);
  never edit them by hand, and add a file to the allowlist instead of copying it by
  hand. Tests and the packager read them, so `cargo test --workspace`, `cargo run`
  and a release work without `ref/`: a plain `git clone` is enough.
- **Fixtures are the definition of done.** A ported module is done when its fixture
  diff is empty, not when the code "looks right".
- **Keep Rune pinned.** `rust/Cargo.toml` holds the `rune` rev, and the same rev in
  the `[patch.crates-io]` table for the six crates Rune vendors. Bump all of them
  together in a dedicated commit and re-run the UI checks when you do. A stale
  patch rev can still compile when the vendored crate's version did not change, so
  `devenv tasks run check:rune-pin` and CI check that the revs match and that
  `Cargo.lock` has no unused patches.
- **Rune problems are documented here, not filed elsewhere.** Add each one (symptom, cause,
  workaround and where it lives) to [docs/rune-issues.md](docs/rune-issues.md), and re-check
  the list when Rune is bumped.
- **Static game data stays** as shipped by upstream/EE2 for now. Access it through
  the data layer so it can be swapped later.
- Do not send PRs or issues to Exiled Exchange 2: its `AI_POLICY.md` forbids
  agent-generated contributions. Upstream Awakened PoE Trade takes normal PRs, but
  this repo does not contribute Rust code there.
- **Claim issues before working on them.** When you start on a GitHub issue, assign
  it to the user you are working for (`gh issue edit <n> --add-assignee "@me"`). If
  it is already assigned to someone else, ask the user explicitly whether to start
  before doing any work on it.
- Game files, item text and the trade site belong to Grinding Gear Games. Keep API
  behaviour to what the originals do (rate limits, User-Agent, one action per
  keypress).

## Commands

```sh
devenv shell                       # Rust 1.99.1, Node 24, Python, cargo-xwin
devenv tasks run check:all         # fmt + clippy + cargo test + Rune pin check
devenv tasks run ref:apt:latest    # bump the PoE1 reference to upstream master
EE2_TAG=v0.16.3 devenv tasks run ref:ee2:release   # bump the PoE2 reference to a tag
devenv tasks run assets:sync       # re-copy assets/ and testdata from the refs
python3 tools/refs.py fetch        # check out the references into ref/ (ignored)

cd rust
cargo test --workspace
cargo run -p wraex-app
cargo run -p wraex-app -- --snap /tmp/wraex.png
```

Reference tests (only when touching the fixture harness); fetch the reference first
(`python3 tools/refs.py fetch`, or `golden:prepare`, which fetches and prepares it):

```sh
cd ref/ee2/renderer
npm ci && npm run make-index-files && npx vitest run   # 527 pass / 2 skip at v0.16.3
```

The index files are generated, not committed; without `make-index-files` the suite
reports dozens of bogus failures. Use `npm ci` (never `npm install`, which rewrites
the reference's lockfile), and Node 24, matching EE2's own CI. PoE1 has no tests
beyond `main/build/apprun-patch.test.mjs`, and no npm script for its indexes
(`node src/assets/make-index-files.mjs` builds them; `golden:prepare` does both).

## Layout

- `rust/crates/core` — game-agnostic: item model, stats/filters, trade queries, API.
- `rust/crates/game` — the `Game` trait; only game-specific behaviour goes here.
- `rust/crates/poe1`, `rust/crates/poe2` — per-game parsers, data and filters.
- `rust/crates/platform` — window tracking, overlay, hotkeys, clipboard, logs.
- `rust/crates/app` — the Rune UI shell.
- `rust/crates/golden` — loads fixtures and compares Rust output with them.
- `refs.json`, `tools/refs.py` — the two references (url, tracked branch or tag,
  pinned rev) and the script that fetches them: `python3 tools/refs.py fetch` checks
  out `ref/apt` and `ref/ee2` at their revs (ignored tree, never committed).
- `assets/poe1`, `assets/poe2` — vendored runtime data the app reads (English game
  data, the images the UI draws, `icon.png`) plus each reference's `LICENSE` and a
  `SOURCE` commit line. Refreshed by `tools/sync-assets.py`; the app, the tests and
  the packager read them.
- `rust/crates/poe2/testdata/ee2-specs` — vendored EE2 spec test inputs (trade-data
  snapshots and fetch responses), same sync.
- `tools/golden` — the fixture harness (vitest, runs the references); its README is
  the contract. Corpus in `tools/golden/corpus/`, fixtures in `fixtures/<game>/<case>/`.
- `tools/package` — the release packager (Python): `cargo build --release` plus
  `dist/wraex-<version>-<target>/` with the binary, the vendored `assets/` and
  `licences/`. `rust/crates/core/src/assets.rs` is where the app finds that directory
  at runtime.

Item names and serialisation follow upstream's `ParsedItem` (`rawText`, `"Rare"`).
Add fields only with the module that produces them; do not guess at the shape.

## Checks the agent can run itself

- `cargo fmt` / `cargo clippy -D warnings` / `cargo test`.
- devenv installs git hooks: fmt on commit, the Rune pin check and clippy on push,
  so run `cargo fmt --all` in `rust/` before committing (hooks can be skipped with
  `--no-verify`, which is why CI still repeats the cheap checks).
- PR CI skips the slow game-data and render tests and the headless smoke (they run
  on push to development and main), so run the full suite locally before a PR:
  `cargo test --workspace`, which `devenv tasks run check:all` already runs.
- Rune pin: `devenv tasks run check:rune-pin`.
- Fixture diff: `devenv tasks run check:fixtures` (runs `golden:prepare`, which
  fetches the references and builds their indexes unless already done at the pinned
  revs, then regenerates and fails on any change in `fixtures/`). Never edit a
  fixture by hand; add corpus cases instead.
- Vendored assets: `python3 tools/sync-assets.py --check` (fixtures.yml runs it before
  the TS references). Re-sync after a reference bump instead of editing the copies.
- UI: render headless with `--snap` and inspect the PNG and element tree (phase 5).
- Workflows: `devenv tasks run ci:local` / `ci:fixtures:local` / `ci:release:local`
  run ci.yml / fixtures.yml / release.yml with `act` (needs Docker; `.actrc` runs
  ubuntu-latest as emulated amd64 on Apple Silicon, so it is slow but validates the
  workflow end to end). Cache saves fail there (`tar` cannot stat under Rosetta), so
  local runs are always cold; time the workflows on GitHub, not locally.

## Screenshots and video

Every PR follows [.github/pull_request_template.md](.github/pull_request_template.md).
A PR that adds a feature or changes anything visible must show it working, with
screenshots (`--snap`, or a capture of the running overlay) or a short video. Only
PRs with nothing to see (CI, tooling, refactors, parser or data work) may say
"None: <why>" instead.

`gh` cannot upload images, so put them on the orphan `pr-media` branch, in a
folder named after your PR branch, and link them with `?raw=true` (the repo is
private, so raw.githubusercontent links do not render):

```sh
git fetch origin pr-media:pr-media 2>/dev/null
git worktree add /tmp/pr-media pr-media 2>/dev/null \
  || git worktree add --orphan -b pr-media /tmp/pr-media
mkdir -p /tmp/pr-media/<branch> && cp /tmp/wraex.png /tmp/pr-media/<branch>/
git -C /tmp/pr-media add -A && git -C /tmp/pr-media commit -m "Media for <branch>"
git -C /tmp/pr-media push -u origin pr-media && git worktree remove /tmp/pr-media
# ![overlay](https://github.com/Dumspy/wraex/blob/pr-media/<branch>/wraex.png?raw=true)
```

Look at each image before linking it; an empty or wrong window is not evidence.
