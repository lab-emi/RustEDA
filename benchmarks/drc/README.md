# IHP marker replay

Use the suite revision in `git.RustEDA` in [standard.json](standard.json)
and [maximal.json](maximal.json). From a clean recursive checkout on macOS
with the pinned Rust toolchain, supply an absolute `DESIGNS` directory
containing the GDS input from the [manifest](../../modules/RustDRC/benchmarks/ihp_tapeouts.json).
Keep the layout private unless you have permission to share it.

```sh
export CARGO_TARGET_DIR="$PWD/.work/target/RustDRC"
out="$PWD/.work/drc-replay"
mkdir -p "$out"
cd modules/RustDRC
for profile in standard maximal
do
  python3 benchmarks/bench_ihp_tapeouts.py --phase p21 \
    --design-dir "$DESIGNS" --output-dir "$out/$profile" \
    --deck-profile "$profile" --design ocdcpro_poc --suite all
  python3 benchmarks/project_p21.py --replay "$out/$profile/results.json" \
    > "$out/$profile-public.json"
done
```

For the complete P2.1 batch, use a fresh output directory and omit
`--design ocdcpro_poc --suite all` from the same command. Check
[all standard cases](p21-standard.json) and [all maximal cases](p21-maximal.json).
The raw run date in the catalog is the UTC completion date. Results
include separate views of the same layout and repeated thread counts.

Review every `matched` field, exit and marker digest. The historical
inventory supplies the selected thread counts. A successful replay of a
violation report still describes a failing layout. The recorded elapsed
time and memory include process startup. The machine was shared and the
historical source tree was modified. Do not rank implementations from
these observations.
