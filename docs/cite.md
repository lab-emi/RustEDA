# Cite a result

Cite the software revision that produced the result. A link to the
latest documentation can change independently of the measurement.

```sh
git rev-parse HEAD
git submodule status --recursive
```

## Software

Download [CITATION.cff](../CITATION.cff) for the software metadata.
Use **RustEDA contributors. RustEDA. Computer software.** Append the
year, full suite revision and a permanent link to that revision in the
[repository](https://github.com/lab-emi/RustEDA). For an engine-only
experiment, cite that engine's repository and commit as well.

## Measurements

Include the [record](receipts.md), its SHA-256 digest and the relevant
row or design. Identify the host, process and tool revisions, constraints,
selected checks, sample size and known omissions. Report changes to the
recipe and state whether the source tree was modified.

For a historical comparison, cite both the original measurement and
[the correction](errata.md). Cite the design authors and reference tools
separately. The [merged bibliography](references.bib) supplies keys for
background literature. It does not identify a software release.
