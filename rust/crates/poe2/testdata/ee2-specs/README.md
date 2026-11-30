# EE2 specs snapshots

Vendored copies of the three files the Rust tests take from Exiled Exchange 2's
`renderer/specs/`, so `cargo test --workspace` passes without the `ref/ee2`
submodule checked out. They are the `EE2_SPECS` allowlist in `tools/sync-assets.py`.

| file | read by |
| --- | --- |
| `data/items.json`, `data/stats.json` | `wraex_poe2::data::reference_trade_data()`: EE2's snapshot of `/api/trade2/data/{items,stats}`, used by every PoE2 test that loads `Data`; the harness's `src/setup.ts` serves the same files to the reference pipeline |
| `docs/fetchResponses.json` | `crates/poe2/src/lib.rs` (`display_items_match_the_fixtures`), `crates/poe2/src/results.rs` (the row tests) and the harness's `src/poe2.test.ts` (display-item listings) |

Everything else under EE2's `specs/` stays in the reference: it is TypeScript test
code, or a file the golden harness reads from `ref/ee2` (its client log), not
anything this tree serves.

The files are MIT, like EE2 (see `LICENSE`); `SOURCE` records the upstream URL and
the commit they came from. **Never edit them by hand**: after moving the
reference, run `python3 tools/sync-assets.py` from the repo root, which refreshes
this tree too and deletes files that are no longer in the allowlist.
