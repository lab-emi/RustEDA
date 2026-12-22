# Historical comparison inputs

The five receipts pinned by the [phase 10 campaign](../../../docs/benchmarks/phase10-pure-rust-campaign.json)
describe earlier experiments. Their projections retain the measurements used by
the plan tracker, including unsuccessful checks and missing values. The three
`gf180_*` supplements describe separate producer, layout and fill samples.
A verified projection establishes the identity of historical data. A live
comparison remains unverified.

Each file records the original Git revision, source path, byte count, schema and
SHA-256. The [tracker](../../../scripts/plan_tracker.py) pins the original and
projected bytes separately. A shallow checkout can validate the projections
without checking out deleted material.

From the repository root in a clone containing the original commit, run

```sh
python3 scripts/project_historical_baselines.py --check
```

The command reads the pinned blobs directly, compares the five original hashes
and sizes with the campaign, and re-derives all eight files. Omit `--check`
to write the projections. Neither command runs a benchmark.
