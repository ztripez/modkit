<!-- BEGIN locus-onboarding -->
## Locus architecture

Read the [Locus coordinator](.agents/skills/locus-suite/skills/locus/SKILL.md) before planning any code change, with detail proportional to the change. Consult the map before changing responsibilities, ownership, dependencies, or contracts.

For the first map, run `locus work onboard --onboarding --intent "Map the existing architecture"`. Trace one maintained flow, record its roles in `architecture.locus`, and attest them in source with `@locus` annotations. Set the first-party source scope in `locus.toml`, then follow the coordinator to close the work with evidence using `locus check --complete onboard --feedback <file>`.

For each later change, decide where it belongs before planning it. Register with `locus work <id> --intent <intent> --activity <name>`, read the component tree it prints, inspect the candidate owners with `locus context <component> --work <id>` without `--brief`, write a placement proposal and record it with `locus work <id> --place <file>`, and quote that placement in the plan. Edit only after `locus work <id> --status` reports `placed`. A unit already marked `reconciled` never reports it; continue, and it keeps the mark. `not_required` means proceed; the gate does not apply to that unit.

Later units need a source contract (`[contract]` in `locus.toml`). List each component the work deletes in the placement's `removed_components`. Required skills only accumulate across amendments. Close each unit with `locus check --complete <id> --feedback <file>`; restore any policy it reports as weakened. Record one under `[[policy_changes]]` in that file, with its `change` and a `reason`, only when the task called for that change. After installing a new Locus version, run `locus onboard --update` and follow what it prints.
<!-- END locus-onboarding -->

### First check in a fresh Modkit checkout

The map is shared. Each checkout keeps its own ignored `.locus` work records.
On a code-only volume, link `.locus` to an empty, persistent directory outside
that volume before registering work. Keep an existing checkout's records intact.

On a fresh checkout with no checkpoint, review the map against the photo example
and the integration tests cited in [the onboarding feedback](docs/locus-onboarding.toml).
If the recorded flow matches this revision, establish the local checkpoint once.

```sh
locus work onboard --onboarding --intent "Map the existing architecture"
locus context composition --work onboard
locus check --complete onboard --feedback docs/locus-onboarding.toml
locus check
```
