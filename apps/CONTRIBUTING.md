# Engineering Judgment Rules (`apps/`)

Layout, SPDX headers, line limits, dependency edges, exact pins, `unsafe`, `Rc`/`RefCell`, typed CLI enums, `/tmp`, and local-path rules are enforced by `cargo xtask layout`, `cargo clippy`, and CI. Follow these non-mechanizable rules:

1. **Source boundaries**: Never copy or inspect GPL/restrictive or competitor source; compare external tools only as black-box binaries.
2. **Honest status**: Never report unchecked properties as passing or missing metrics as `0`; emit `null` / `"not_analyzed"` / `"unchecked"` with explicit scope.
3. **No silent drops**: Never silently skip unknown inputs, cells, or pins; report a coded diagnostic or error.
4. **Bounded work**: Bound traversals and output lists with explicit caps and `truncated` indicators.
5. **Determinism & integer units**: Use deterministic sorting/tie-breakers, integer layout units, and zero timestamps/paths in deterministic outputs.
6. **Negative controls**: Test failure, truncation, and missing-data paths on synthetic inputs.
7. **Commits**: Conventional Commits with DCO sign-off (`git commit -s`).
