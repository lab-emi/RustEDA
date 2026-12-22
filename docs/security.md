# Security and reporting

If a problem could expose private data, write outside a workspace or
compromise a user, report it privately. Use the maintainer contact on the
[project profile](https://github.com/lab-emi) and follow the
[suite reporting policy](../SECURITY.md). The [Studio policy](../apps/SECURITY.md)
also covers the workbench. Keep sensitive reports out of
public issues, screenshots and CI logs.

## What to include

- The affected repository, full commit, platform and relevant features.
- The expected behavior, observed impact and smallest safe reproducer.
- Whether the input came from a project file, model, archive or external
  tool. Give the input format and its size.
- A way for the maintainer to contact you privately.

Use synthetic data when possible. Remove credentials, host paths and
proprietary process or design information. Confirm that you can share
every attachment before sending it.

For a reproducible numerical discrepancy without a security impact,
follow the [development guide](development.md). Include the settings,
input identities and expected and observed verdicts.
