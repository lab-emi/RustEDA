# Integrated applications

`apps/` holds `rusteda-cli`, `rusteda-flow`, `rusteda-studio`, and `xtask` in one Cargo workspace pinned to an exact `modules/RustEDA-Common` commit.

- Public entrypoint: `./rusteda` (`flow`, `studio`, and workspace commands).
- Developer wrapper: `./dev build RustEDA` (or `--no-default-features` for headless builds).
- Compatibility: legacy `rustlane.*` on-disk schema identifiers remain readable for existing checkpoints and receipts.
