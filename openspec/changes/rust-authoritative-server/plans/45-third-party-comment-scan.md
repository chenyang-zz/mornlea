# Comment audit third-party boundary

> **Active boundary (post-Py4Godot removal):** Py4Godot and embedded CPython have been removed from `apps/mornlea-godot`. `apps/mornlea-godot/addons/py4godot` is no longer present and is no longer an active third-party comment-scan target or exclusion. `apps/mornlea-godot/addons/mornlea_bridge/` is project-owned and remains covered by first-party comment scanning. Do not add blanket `addons/` exclusions or use gitignored status to omit first-party code.

## Historical repair record (at `55201442`)

At stage gate `55201442` (prior to Py4Godot removal), full `make rust-check` passed, Linux `dev-check` stopped at unchanged Darwin-only Go app build constraints, and `audit-race` failed because comment scanning parsed ignored third-party files under `apps/mornlea-godot/addons/py4godot` as first-party JavaScript. That narrow controller-owned repair aligned the shared comment collector (`collectFirstPartyCommentSources`) with the then-existing third-party provenance boundary without weakening English-comment policy, skipping all `addons/`, omitting gitignored first-party code, suppressing parser errors, or updating the debt baseline. That exclusion has since been retired following the removal of Py4Godot.
