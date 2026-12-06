# Development

```sh
git clone --recurse-submodules https://github.com/lab-emi/RustEDA.git
cd RustEDA
./dev status --json
./dev doctor
./dev shared
./dev test RustEDA --no-default-features
python3 scripts/check_repository_boundaries.py
```

Baseline tools: Git, Python 3.11+, and Rust `>= 1.100.0` (`./dev` discovers `CARGO`, `PATH`, or `~/.cargo/bin/cargo`; `rustup` is optional). There is no root Cargo workspace; `apps/` consumes `modules/RustEDA-Common` at a pinned exact commit.

Build docs locally into `.work/docs-site`:

```sh
python3 -m pip install -r docs/requirements.txt
python3 scripts/build_docs.py
```
