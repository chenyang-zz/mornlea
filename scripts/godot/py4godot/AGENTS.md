# Embedded Python build

- `build-inputs.env` pins Darwin inputs, toolchain, SDK and deployment target. `linux-build-inputs.env` pins the Linux derivative. Both isolate the interpreter, preserve caller ownership of `Array` and `Dictionary` arguments and release temporary Variant results. Darwin repairs NIL construction. Linux uses `free` for script string buffers allocated with `malloc`.
- `build-main.py` generates native sources and headers, then links the native libraries with staged CPython, the pinned toolchain and offline Cython. It uses at most four workers, keeps logs and replaces output only after linking.
- [The installer](../build-python-runtime.sh) verifies archives, patches, native libraries and the complete addon before installation. On Linux, a missing `main.so` or `utils.so` triggers a rebuild of both. Each has a separate pinned SHA-256 digest. A compatible linker matters for byte-identical cold builds. Builds disable bytecode writes. Runtime bytecode caches remain separate from static payload checks.

`python3 -m unittest discover -s scripts/godot/py4godot -p build_main_test.py` checks the builder. Native Dictionary and Array marshalling and the isolated export tests qualify each derivative separately.
