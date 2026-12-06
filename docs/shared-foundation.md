# Shared foundation workflow

`modules/RustEDA-Common` owns `rusteda-core`, `rusteda-workspace`, `rusteda-formats`, `rusteda-compute`, and `rusteda-cli-common`. Consumer repositories (`RustSys`, `RustSTA`, and `apps/`) pin one exact Git `rev` (enforced by `./dev shared` and `cargo xtask layout`).

To update a shared crate:

1. Implement, test, and push on `modules/RustEDA-Common` first so the commit SHA is reachable over HTTPS.
2. Update the exact `rev = "<sha>"` pin in consumer `Cargo.toml` manifests and refresh `Cargo.lock`.
3. Update submodule gitlinks and verify with `./dev shared` and `cargo xtask shared check`.
