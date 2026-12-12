# Native engine ABI bridge

`nativeabi` is the only Go entry point to the `mornlea_engine` C ABI. Domain packages construct semantic inputs. This package validates and translates ABI calls.

- Do not add a production Go fallback. Validate layout, capacity, numeric ranges, and overflow before calling C. Rust must validate pointers and lengths independently.
- Keep Go memory valid only for the synchronous call and never let Rust retain Go pointers.
- Change the C header, Rust exports, Go bridge, ABI version, and cross-language capacity checks together.
- Raw oracle tests may read frozen evidence. Optional drafts must be created exclusively outside the repository.

## Focused checks

`go test ./packages/shared/nativeabi -race -count=1`. For Rust changes, run `make rust`.
