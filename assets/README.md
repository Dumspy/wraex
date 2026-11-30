# Assets

`poe1/` and `poe2/` are copies of the runtime files Wraex reads, vendored so the
workspace builds and tests without the `ref/` submodules checked out:

| tree | upstream | upstream path |
| --- | --- | --- |
| `poe1/` | [Awakened PoE Trade](https://github.com/SnosMe/awakened-poe-trade) | `renderer/public/` |
| `poe2/` | [Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2) | `renderer/public/` |

They are not all of `renderer/public`: an allowlist in `tools/sync-assets.py`
(`DATA_FILES`, `ICON`, `IMAGES`) names every copied file — English data only (the
app hard-codes `en`; non-English clients are out of scope), `icon.png` (not
`icon.ico`) and the images the UI draws. The other languages,
`item-drop.json(c)`, `patrons.json`, `remnants.json` and the art nothing draws are
not copied; add a name to the allowlist when the code starts using a new file.

Each tree keeps the reference's layout, so `poe1/data/en/items.ndjson`,
`poe1/images/<name>` and `poe1/icon.png` are the files the game crates read in
development. That is also the layout of the `assets/` directory in a release
package (`tools/package/package.py`): a packaged install reads the same paths
from its own root. `icon.svg` beside them is Wraex's own logo, not a copy.

The files are MIT, like the references (see each tree's `LICENSE`); `SOURCE`
records the upstream URL and the commit the copy came from. **Never edit them by
hand**: after moving a reference (`ref:apt:latest`, `ref:ee2:release`), run

```sh
python3 tools/sync-assets.py
```

from the repo root. It rewrites these trees from the allowlist, deletes files that
are no longer listed, and `--check` reports drift without copying. Nothing here is
generated at build time: the release package copies these directories as-is.
