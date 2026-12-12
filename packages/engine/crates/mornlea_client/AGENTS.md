# Rust graphics client

This crate owns the macOS window, input, GPU renderer, and in-process WKWebView. Windowing and rendering compile only on macOS. The camera math is portable. The Go client owns game and menu state, the Go ABI bridge, and audio output.

- `src/ffi.rs` implements the client ABI. Keep it in sync with [the C header](../../include/mornlea_client.h), the [Go bridge](../../../client/client/), the ABI version, and cross-language tests. Validate the calling thread, handle, layout, lengths, and capacities before touching caller buffers. Convert panics to status codes and leave caller output unchanged on failure.
- `src/render/` owns pass order, resource pools, shaders and GPU layouts. After warmup, reuse per-frame resources. Report capacity exhaustion or apply the existing whole-batch skip policy.
- `src/webview.rs` embeds [the frontend](frontend/AGENTS.md) and serves it through `mornlea://`. `src/overlay.rs` owns native input participation. Apply the first phase and cursor state on mount. Clear native key and button state at focus handoff. Captured `GameOverlay` passes input through to winit. Free cursor and game panels let the WebView consume it.
- `src/capture.rs` handles offscreen capture. Capture and benchmark paths use no interactive window, cursor capture, WebView, or audio device. Keep the environment-gated overlay spike out of production input handling and the ABI.

From `packages/engine`, run `cargo test -p mornlea_client --locked`. See the [window spec](../../../../openspec/specs/rust-client-window/spec.md) and [renderer spec](../../../../openspec/specs/rust-client-render-cutover/spec.md).
