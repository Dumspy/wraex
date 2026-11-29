# Inter 4.1

The text face of Wraex's own design (`docs/design/`), replacing the Fontin and Friz Quadrata
faces upstream ships.

- Source: <https://github.com/rsms/inter/releases/tag/v4.1>, `Inter-4.1.zip`, the static faces
  in `extras/ttf/`.
- `Inter-Regular.ttf`, `Inter-Medium.ttf`, `Inter-SemiBold.ttf`, `Inter-Bold.ttf` — weights 400,
  500, 600 and 700, family `Inter`.
- `LICENSE.txt` — the release's own licence file, SIL Open Font License 1.1.

`rust/crates/app/src/theme.rs` compiles the faces in (`FONTS`). Do not edit these files. To bump,
copy the same four faces and `LICENSE.txt` out of the newer release and update this README.
