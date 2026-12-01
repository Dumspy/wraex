<img src="assets/icon.svg" width="64" height="64" alt="">

# Wraex

A native Rust rewrite of [Awakened PoE Trade](https://github.com/SnosMe/awakened-poe-trade)
(PoE1) and [Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2) (PoE2),
with a [Rune](https://github.com/anomalyco/rune) UI.

Both originals are Electron + Vue apps that parse the item text you copy in game,
build a trade-site query and show price results in an overlay. Wraex keeps that
behaviour and drops Electron, with one game-agnostic core shared by both games.

**Status: pre-alpha, repo skeleton.** No parsing, trade or overlay code is ported
yet. The roadmap and the reasoning behind it are in [PLAN.md](PLAN.md).

## Layout

```
rust/                    Cargo workspace (all Rust code)
  crates/core/           game-agnostic types: item model, trade queries, API client
  crates/game/           the trait each game implements
  crates/poe1/           PoE1 parser and data, ported from ref/apt
  crates/poe2/           PoE2 parser and data, ported from ref/ee2
  crates/platform/       window tracking, overlay, hotkeys, clipboard, logs
  crates/app/            the Rune desktop app (binary: `wraex`)
  crates/golden/         loads the fixtures for Rust tests
refs.json                the two references: url, tracked branch or tag, pinned rev
tools/refs.py            fetches them at those revs into ref/ (`python3 tools/refs.py fetch`)
ref/apt/, ref/ee2/       reference checkouts when fetched: git-ignored, never committed
assets/poe1|poe2/        vendored game data, images and icons the app reads (tools/sync-assets.py)
tools/golden/            fixture harness that runs the TypeScript reference code
tools/package/           builds a release: binary + the assets it reads at runtime
fixtures/<game>/<case>/  golden fixtures: input.txt, options.json, parsed.json, presets.json, trade/
```

The TypeScript apps are never merged into this repo. They are pinned checkouts that
produce reference output; the Rust port matches that output exactly.

## Developing

Everything (Rust 1.99.1, Node 24, Python, `cargo-xwin`) comes from Nix/devenv:

```sh
devenv shell                 # dev shell
devenv tasks run check:all   # fmt + clippy + tests + Rune pin check
```

Without devenv, any Rust 1.99.1 toolchain works for the crates in `rust/`.
The Node version matters for the reference apps: EE2's CI uses Node 24.

```sh
cargo run --manifest-path rust/Cargo.toml -p wraex-app      # or: cd rust && cargo run -p wraex-app
cargo test --manifest-path rust/Cargo.toml --workspace
```

A plain clone is enough: the tests and the packager read the vendored copies in
`assets/` (and `rust/crates/poe2/testdata/`). The TypeScript references are only for
the golden fixture harness and for refreshing those copies, and are fetched on demand
at the revs in `refs.json`:

```sh
python3 tools/refs.py fetch   # ref/apt and ref/ee2, shallow, git-ignored
```

`python3 tools/sync-assets.py` re-copies the vendored files after a bump; the
allowlist in that script (English data, the images the code draws) is what gets
copied, not all of the references' `renderer/public`.

`devenv tasks run ref:apt:latest` and
`EE2_TAG=v0.16.3 devenv tasks run ref:ee2:release` bump the rev in `refs.json` (to
upstream master and to a release tag), re-sync the vendored assets and regenerate the
fixtures. Bumping a reference is how drift shows up: review the diff in `refs.json`,
`assets/`, the testdata and `fixtures/`, and port until the Rust output matches.

## Packaging a release

A development build reads the game data, images and tray icon from the vendored
`assets/` trees (`tools/sync-assets.py` refreshes them from the `ref/` checkouts). A
release ships those files beside the binary, so it runs wherever it is unpacked:

```sh
python3 tools/package/package.py                  # host target -> dist/wraex-<version>-<target>/
python3 tools/package/package.py --archive zip    # plus dist/wraex-<version>-<target>.zip
python3 tools/package/package.py --target x86_64-pc-windows-msvc --archive zip --installer
                                                  # plus the NSIS setup exe (needs makensis, ImageMagick)
```

The app looks for `assets/` next to its executable (or `Contents/Resources/assets` in
a macOS bundle); `WRAEX_ASSETS` points it at another directory. `assets/<game>/` holds
the reference's `data/<lang>/`, `images/` and `icon.png`, and `licences/` the notices.
`--installer` builds the assisted per-user setup
(`tools/package/installer.nsi`) from the packaged directory. The Windows package also
holds `wraex-launcher.exe` (`rust/crates/launcher`), which the setup installs as the
install root's `wraex.exe`, with the app in `app-<version>\`. The setup is only the
first install: on every start the launcher checks for a newer release, unpacks its zip
into a new `app-<version>\`, runs its `--self-test` and starts the newest good version,
so an update never touches the running version's files (Dumspy/wraex#110). Its log is
`launcher.log` in the install root. `.github/workflows/release.yml` runs the script on Linux
for a `v*` tag (the Windows build is cross-compiled there) and attaches the archives
and the setup exe to a draft release.

## Porting rules

1. The JavaScript version is the spec. A module is ported when its output matches
   the fixtures byte for byte.
2. Prove the platform before porting features: overlay, hotkeys and clipboard are
   tested on Windows first (phase 2).
3. Keep the Rune rev in `rust/Cargo.toml` pinned, together with the same rev in the
   `[patch.crates-io]` table for the crates Rune vendors; bump them deliberately.
4. Static game data stays as generated by the two upstream projects for now, behind
   the game/data trait so it can be replaced later.

## License

MIT, see [LICENSE](LICENSE). The copyright notice of Awakened PoE Trade is kept as
the license requires, and Exiled Exchange 2 (Kvan7 and contributors) is credited as
the PoE2 source this port derives from.

Game data, item text and the trade site belong to Grinding Gear Games; GGG's API
terms (rate limits, User-Agent) apply to anything Wraex sends.
