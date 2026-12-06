# Shared foundation workflow

`modules/RustEDA-Common` owns `rusteda-core`, `rusteda-workspace`, `rusteda-formats`, `rusteda-compute` (CPU/Metal/CUDA compute kernels & 6D `--device auto` scheduler), and `rusteda-cli-common`. Consumer repositories (`RustSys`, `RustSTA`, `apps/`, and the engine workspaces consuming `rusteda-compute`/`rusteda-workspace`) pin one exact Git `rev` (enforced by `./dev shared` and `cargo xtask layout`).

To update a shared crate:

1. Implement, test, and push on `modules/RustEDA-Common` first so the commit SHA is reachable over HTTPS.
2. Sync any modified shared specs (`docs/specs/*`) and update `verification/shared.sha256` across `RustEDA-Common`, `RustSys`, `RustSTA`, and `apps/`.
3. Update the exact `rev = "<sha>"` pin in consumer `Cargo.toml` manifests and refresh `Cargo.lock`.
4. Update submodule gitlinks and verify with `./dev shared` and `cargo xtask shared check`.
