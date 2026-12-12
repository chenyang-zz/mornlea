# Visual capture

`capture` renders fixed scenes with an offscreen application and compares them with tracked world goldens. It depends on `app` and must not depend on `benchmark`.

- Review expected image changes before updating goldens. Missing baselines must fail instead of being created during normal checks.
- Use the shared golden path and app capture dimensions. Keep the scene list and the root visual-golden index in sync when scenes are added, removed, or renamed.
- Use frontend visual checks for WebView HUD and game panels. Keep world, lighting, and material coverage in the offscreen renderer.
- Motion demos use the bounded recorder and do not update or compare the formal scene goldens.

## Focused checks

`go test ./packages/client/cmd/mornlea/capture -race -count=1` and `make visual-check`.
