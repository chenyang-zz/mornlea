# Code and tests

- Preserve unrelated changes and the user's work. Keep edits scoped to the requested behavior. Do not overwrite history, bypass hooks or publish externally without authorization.
- Follow the [source length and module placement rules](../docs/continuous-integration.md#source-length-and-module-placement) for new code. Check staged paths with `python3 scripts/ci/check-source.py`.
- Keep ownership and failure behavior explicit at package and language boundaries. Prefer existing APIs over parallel implementations.
- Write new or revised source comments in English. Explain ownership, lifetime, compatibility or a non-obvious decision. Put Go identifiers in backticks. Keep task IDs out of source comments.
- Test observable outcomes, error paths and cross-language parity. Keep Go tests beside the package they exercise. Group related cases together and share helpers within their package.
- Preserve test discovery, subtest names and build constraints when moving tests. Use real integrations to verify behavior that a test double cannot demonstrate.
- Use one English line for commit messages and pull request titles. Use `type(scope): subject` with an optional scope, a lowercase imperative subject and no final period. Types are `feat`, `fix`, `docs`, `refactor`, `perf`, `test` and `chore`.
- Use the [pull request template](../.github/PULL_REQUEST_TEMPLATE.md) for English summaries and actual validation results.
