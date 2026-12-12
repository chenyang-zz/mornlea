# WebView frontend

This Vite, TypeScript, and React app presents Go-owned menu, HUD, and game panel state. It sends user intents back through WKWebView. Rust embeds the committed `dist/` bundle and serves assets through `mornlea://`. Keep application code free of network requests and browser persistence.

## Bridge and UI

- `src/bridge/schema.json` defines downlink state and uplink events. Update it with the checked types and guards in `src/bridge/client.ts`, `src/bridge/game.ts`, `src/bridge/hud.ts`, `src/bridge/validation.ts`, and the [Go bridge](../../../../client/client/). Reject unknown actions, fields, events, and invalid values. Ajv is a test dependency.
- Game panels send semantic area, slot, and operation with the current view token. Go validates all actions and rejects stale tokens. Render authoritative inventory, crafting results, and timing values as supplied. HUD icons use bounded embedded PNG data URLs.
- Define theme and motion in `src/tokens.css`. Keep sage for interaction, wheat for progress and emphasis, and danger red for errors. Preserve reduced motion, keyboard semantics, and the existing CSS class prefixes. `src/ui/pixel.tsx` wraps `pixel-retroui`. `src/ui/copy.ts` owns fixed local text.
- Use the pinned Corepack pnpm with `corepack pnpm install --frozen-lockfile`. Build `dist/` with Vite and keep its stable filenames for Rust includes. Ship the bundled Fusion Pixel font with its license. Bridge tests live in `src/bridge/`. UI tests use injected bridge sinks.

## Visual baselines

`visual/fixture-names.ts` and `visual/fixtures.tsx` register component fixtures. `visual/export-catalog.mjs` exports the real Go icon and recipe data for fixtures. The local Chrome comparison writes candidate and diff images to `build/visual-ui/`. Its isolated build uses `visual-dist/`. `CHROME_BIN` selects the browser.

From the repository root, run `make frontend-check` for type, behavior, and bundle checks. Run `make frontend-visual-check` for UI screenshots against [the committed PNGs](../../../../../testdata/visual-golden/ui/). Use `make frontend-visual-update` for intentional baseline replacements. See the [menu spec](../../../../../openspec/specs/webview-menu-ui/spec.md) and [game overlay spec](../../../../../openspec/specs/game-overlay-webview/spec.md).
