# Entity simulation

`entity` owns authoritative player, companion, and hostile state and their gameplay settlement.

- Route all world writes through the current tick's `*realm.Mutation`. Stage related inventory, durability, container, and block changes before committing them. Rejection must leave no partial result.
- Pass simulation and physics tunables through `TickInput`. Do not read global active tunables during entity processing or depend on `runtime`.
- Return domain results through `contract`. Do not publish network or persistence data here.

## Focused checks

`go test ./packages/server/sim/entity -race -count=1`.
