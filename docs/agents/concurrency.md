# Edit a revision without losing another writer's work

Two agents inspect the same sheet. One moves a symbol while the other
connects a pin to its old position. The second edit must be reconsidered
against the new geometry, even if a simple retry would succeed.

| Interface | Read before writing | Supply on mutation | Conflict |
| --- | --- | --- | --- |
| Revisioned flow workspace | Current HEAD and request identity | `--base-rev` on the revisioned command | Exit 4 |
| RustSchem sheet | `payload.rev` from `inspect` | `--base-rev` with the edit batch | Exit 2 and `RSCHEM_REVISION_CONFLICT` |
| Design-file run | Hash the design and every effective input | Dedicated output directory | Do not treat this directory as a revisioned session |

## Coordinate workers

1. Read the current revision. Retain the exact token with the decision that used it.
2. Submit the operation against that token. `workspace.lock` serializes critical
   sections. Do not remove the lock or hold it across an external tool run.
3. For a revisioned flow, `prepare` claims work. Inspect the active request
   with `worker` and execute only that bound request. Submit the matching
   receipt with `finish` and the required revision.
4. On conflict, discard the obsolete plan. Reload the latest state, recompute
   the change and retry only if it still makes sense. Keep a retry budget.
   Never substitute the newest revision into an old operation automatically.

```sh
cli=.work/target/RustEDA/release/rusteda
"$cli" flow prepare --help
"$cli" flow worker --help
"$cli" flow finish --help
```

## Reproduce a conflict

On a disposable schematic, save the revision from `inspect`, apply a valid
batch and submit it again using the old token. Verify that the second attempt
left the file unchanged. The [sheet walkthrough](../../modules/RustSchem/docs/cli-and-agents.md#optimistic-concurrency---base-rev)
has a complete example. A conflicting batch token and CLI token are an
invalid operation, distinct from a stale revision.

For flow state, run `cargo test --locked -p rusteda-flow --test workspace_contract`
from `apps/`. The [workspace tests](../../apps/crates/apps/rusteda-flow/tests/workspace_contract.rs)
cover conflicts and preservation of HEAD. The [worker tests](../../apps/crates/apps/rusteda-flow/tests/worker_contract.rs)
exercise request and receipt binding.
