# Historical Ibex SG13G2/EZ130 records

Use this index to check the provenance of the
[host notes](../../../integration/ibex_host_benchmark/README.md) and
[recipe](../../../integration/ibex_sg13g2_ez130/README.md). All three host
comparisons were incomplete. The same-load summaries cover selected stages
on the campaign host. They cannot establish an end-to-end speedup.

The original files contain host-specific details. To verify a digest locally in a
checkout with the full Git history, run the following command at the repository
root. Substitute the corresponding path for any other entry.

```sh
rev=7ab61b556e0d1edbdcc53c7c652e2d76e6c6544b
git show "$rev:docs/benchmarks/ibex-sg13g2-ez130-host-20261113.json" | shasum -a 256
```

For the November 13 campaign, the [redacted IHP record](../librelane/ihp.json)
and [projection method](../librelane/README.md) preserve the comparison limits.
See the [current comparison protocol and results](../../../docs/comparisons.md)
for later experiments.

## Host 2026-11-13

- `docs/benchmarks/ibex-sg13g2-ez130-host-20261113.json`
- `rusteda.ibex-host-benchmark.v1`, 54,407 bytes, `comparison_incomplete`
- SHA-256 `3e5d56cb2a6ab1ffae82a120ea5983bdf04e7844cd10ed3e2eed38a8d0127b84`

## Same load 2026-11-13

- `docs/benchmarks/evidence/ibex-host-20261113-same-load/summary.json`
- `rusteda.ibex-host-same-load-ab.v1`, 13,755 bytes
- SHA-256 `3083bd95c552c09074ab24bfc9c305594bcb8f0595a99bcba4d9efe9de9a42c3`

## Host 2026-11-05

- `docs/benchmarks/ibex-sg13g2-ez130-host-20261105.json`
- `rusteda.ibex-host-benchmark.v1`, 54,239 bytes, `comparison_incomplete`
- SHA-256 `749fb319859aa2c2b1fbdef1711898787703a6335ec67ca1fcc5ceadcafdaf85`

## Same load 2026-11-05

- `docs/benchmarks/evidence/ibex-host-20261105-same-load/summary.json`
- `rusteda.ibex-host-same-load-ab.v1`, 13,073 bytes
- SHA-256 `44bd3d8457c2f364949311b418000bfc2455cf03b03c289c0ffc72b82d6cb5cd`

## Host 2026-11-02

- `docs/benchmarks/ibex-sg13g2-ez130-host-20261102.json`
- `rusteda.ibex-host-benchmark.v1`, 54,362 bytes, `comparison_incomplete`
- SHA-256 `834038f6ede8253cbb60c7544230ad23d61acb2fa2cdf7b4f2ff3929663a63a6`

## Run 16

- `docs/benchmarks/ibex-sg13g2-ez130.json`
- `rusteda.ibex-sg13g2-ez130.benchmark.v1`, 20,467 bytes, `reference_incomplete`
- SHA-256 `74344f5add175341d73d48b6119369e22693389f093e0ea2913a2652ff8236bf`

The reference flow failed main DRC. Its diagnostic outputs do not count as a completed run.

## Aligned select trials

The [native profile](../../../integration/ibex_pdks/NATIVE.md) documents how
to enable the option. The historical report used modeled workloads and
includes incomplete trials. The original measurements do not establish an
operating frequency or a current power advantage.

- `docs/benchmarks/ibex-three-pdk.md`
- Section `Aligned-select power trials`, 53,990 bytes
- SHA-256 `f18be03a3c604647395e067573351342a8256ee9fa742e1f6f85306326ac47cf`

- `docs/benchmarks/evidence/ibex-three-pdk/aligned-select-power-trials.json`
- `rusteda.ibex-aligned-select-power-trials.v1`, 183,175 bytes
- SHA-256 `b6098aad80e85ea20ad2d2a12557446f88e7f9f52a9eccc365f88d263f9dfe3d`
