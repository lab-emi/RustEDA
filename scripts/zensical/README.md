# Renderer trial

The Documentation workflow starts a separate read-only comparison job on
pull requests, pushes to `main` and manual runs. The job has no upload step
and no Pages credentials. Only the Material build supplies a deployment.
The suite uses the same reviewed input list for both renderers.

## Reproduce the comparison

Use a recursive checkout with full history, Python 3.13, Chrome, Node.js
and npm. Start in the suite root.

```sh
python3.13 -m venv .work/docs-env
python3.13 -m venv .work/candidate
.work/docs-env/bin/python -m pip install --require-hashes -r docs/requirements.txt
.work/candidate/bin/python -m pip install --require-hashes -r scripts/zensical/requirements.txt
.work/docs-env/bin/python scripts/build_docs.py
.work/candidate/bin/python scripts/zensical/pilot.py
npm ci --prefix scripts/site-tests --ignore-scripts --no-audit --no-fund
.work/candidate/bin/python scripts/zensical/modules.py --material-python .work/docs-env/bin/python --browser full
npm test --prefix scripts/site-tests -- --full --capture
npm test --prefix scripts/site-tests -- --full --capture --zensical
.work/docs-env/bin/python scripts/audit_release.py site --all-targets
```

The trial writes `.work/docs-zensical/` and `.work/zensical-checks/`.
The module sites live only in temporary directories. RustSTA and RustSys
resolve repository links before rendering. RustSTA also rewrites links in
two verification reports after rendering. All four sites retain their
original home URLs. The comparison normalizes each tab to the first page
in its declared group, including the RustSys benchmark guide.

The standalone comparison checks every HTML file, section index and
local asset before the browser step. CI uses `--browser sample` to open
each home page, examples with tables and line anchors where available,
and the two standalone timing reports. Use `--browser full` before the
migration decision. Both modes use Chromium at 390 and 1440 pixels in
light and dark mode. They check page width, tables, mobile keyboard
navigation and axe findings in both builds. Omitting `--browser` runs
only the static comparison.

## Decide at the review date

The first runs are preflight checks. During January 2027, collect both
jobs' logs for the same commits. In mid-March, record the proposed revision,
reviewers, any differences and the decision before changing the workflow.

| Check | Evidence to review |
| --- | --- |
| Routes | Compare canonical links, tabs, primary navigation, section anchors, assets and article text. Validate every local link in all five sites. On the suite, also check old redirects, sitemap, metadata, contracts and downloads. |
| Search | Check section locations in each site. Test the suite's native UI, old JSON endpoint and archive exclusions. Review relevance with real queries. |
| Formulas and charts | Inspect rendered equations, diagrams, tables and captions against the sources. The suite rejects unrendered math and checks chart text size and overlap. |
| Appearance and accessibility | Compare both sets of suite screenshots. Repeat keyboard, motion, zoom, contrast, screen-reader and narrow-screen checks manually, including the four standalone sites. Automated checks cover only part of this review. |
| Distribution | Recheck dependency hashes, generated assets, bundled license texts and notices for the chosen theme. A local candidate carries no publication approval. |
| Recovery | Keep the prior workflow, source revision, Python locks and site artifact together. Verify the recovery exercise below on the proposed release commit. |

If the gates pass, use a separate reviewed change in mid-April to switch
the Pages artifact and the module workflows. Otherwise retain the last
verified static export and evaluate Sphinx with MyST, Docusaurus and
Starlight against the same checks before May 5, 2027.

## Rehearse recovery

The trial verifies that the Material tree is byte-identical before and
after the run, including failed comparisons. The final command rebuilds
Material in isolation and checks HTML and search hashes. To rehearse a
rollback from another checkout, use the saved good revision and its
recursive submodules, reinstall only the locked Material environment,
build the approved tree, repeat the last command and rerun the Material
browser checks. Compare with the saved artifact from **that revision**.
Test the home page, a deep link, a redirect and search on the preview.
A local rebuild does not verify a live Pages rollback. After a switch,
use the saved artifact or revert the workflow change with a reviewed
commit and verify those routes on the deployed site.
