# Embedded Python build

- `build-inputs.env` pins Darwin inputs and SDK. `linux-build-inputs.env` pins an independent Linux derivative. Patches cover isolation, lifetime and Variant handling. Darwin repairs NIL construction. Linux repairs temporary Variant return ownership.
- `build-main.py` generates native sources and headers, then links the platform library with staged CPython, the pinned toolchain and offline Cython. It uses at most four workers, keeps logs and replaces output only after linking.
- [The installer](../build-python-runtime.sh) verifies archives, patches, both cached native libraries and the complete addon before installation. A compatible linker matters for byte-identical cold builds. Builds disable bytecode writes. Runtime bytecode caches remain separate from static payload checks.

`python3 -m unittest discover -s scripts/godot/py4godot -p build_main_test.py` checks the builder. Native Dictionary and Array marshalling and the isolated export tests qualify each derivative separately.
