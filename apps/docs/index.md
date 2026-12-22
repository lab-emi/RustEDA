# RustEDA Studio

Interactive chip-design workbench built directly on the shared RustEDA disk workspace — inspect hierarchy, timing paths, bounded logic cones, and cross-probe RTL lines in sync with CLI and AI-agent sessions.

[All RustEDA modules](https://lab-emi.github.io/RustEDA/) · [CLI source](../crates/apps/rusteda-studio/src/cli.rs) · [Architecture](../../docs/application-integration.md)

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="assets/rusteda-studio-banner.svg">
  <img src="assets/rusteda-studio-banner.gif" alt="RustEDA Studio workbench: workspace hierarchy, critical-path cone cross-probing, and shared CLI/GUI selection handles" width="1200">
</picture>

## Key Capabilities

- **Zero-daemon live sync**: Reads memory-mapped `.rbin` workspace snapshots (`rev1`, `rev2`, …) without locking out concurrent CLI commands or flow runs.
- **Revision-bound selections (`sel1`, `path1`)**: Engineers and AI agents coordinate over identical shell-safe selection handles persisted in the disk workspace.
- **Headless + GUI modes & unified CLI**: Build full interactive UI via `./dev build RustEDA` or headless inspection (`--print`) via `--no-default-features`; accepts unified global `--device <auto|cpu|gpu|metal|cuda>` (default `auto`), `--threads 0`, and `--format <text|json>`.

## Open a Workspace

```sh
./dev build RustEDA --memory-mib 4096 --timeout 900
./rusteda studio --workspace path/to/ws
```

For headless / CI use, build with `--no-default-features` and pass `--print` to `./rusteda studio`.

## Reference

- [Studio CLI](../crates/apps/rusteda-studio/src/cli.rs) · [Headless Model](../crates/apps/rusteda-studio/src/model/mod.rs) · [Shared Requirement Coverage](verification/requirements.md)
