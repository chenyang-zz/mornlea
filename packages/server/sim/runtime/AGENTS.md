# Simulation runtime

`runtime` owns `Engine`, bounded inboxes, subscriptions, clock state, and fixed tick orchestration. It is the only package that composes simulation owners.

- Keep the phase order in `engine_step.go` deterministic. Each tick shares one realm mutation and commits once before publishing results.
- Capture simulation and physics tunables once per tick and pass them explicitly. Do not reread global snapshots inside authoritative processing.
- Treat sent messages and slices as immutable. Keep inbox, tick, persistence, and publication work bounded and nonblocking.
- A session that newly wants an already-ready chunk still needs one readiness update. Do not repeat it for a stable subscription.

## Focused checks

`go test ./packages/server/sim/runtime -race -count=1`.
