import ctypes
import importlib.util
import os
import platform
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).with_name("build-main.py")
SPEC = importlib.util.spec_from_file_location("build_main", SCRIPT)
if SCRIPT.exists():
    builder = importlib.util.module_from_spec(SPEC)
    SPEC.loader.exec_module(builder)
else:
    builder = None

PYTHON_ROOT = (
    Path(__file__).resolve().parents[3]
    / "apps/mornlea-godot/addons/py4godot/cpython-3.14.4-darwin64/python"
)


class MainBuildTests(unittest.TestCase):
    def setUp(self):
        self.assertIsNotNone(builder, "Native Py4Godot main builder is missing")

    def test_unsupported_host_refuses_before_output_creation(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "untouched" / "main.dylib"
            with (
                patch.object(builder.platform, "system", return_value="Linux"),
                patch.object(builder.platform, "machine", return_value="aarch64"),
                self.assertRaisesRegex(ValueError, "Darwin-arm64"),
            ):
                builder.build(Path(directory), PYTHON_ROOT, output, 4)
            self.assertFalse(output.parent.exists())

    def test_linux_build_requires_pinned_gcc(self):
        with (
            patch.object(builder.platform, "system", return_value="Linux"),
            patch.object(builder.platform, "machine", return_value="x86_64"),
            patch.object(
                builder.subprocess, "check_output", side_effect=["14.2.0\n", "14.1.0\n"]
            ),
        ):
            self.assertEqual(builder.check_host(), "so")
            with self.assertRaises(ValueError):
                builder.check_host()

    def test_version_check_uses_the_compiler_sdk_selection(self):
        env = dict(os.environ)
        env.pop("MACOSX_DEPLOYMENT_TARGET", None)
        with (
            patch.dict(builder.os.environ, env, clear=True),
            patch.object(builder.platform, "system", return_value="Darwin"),
            patch.object(builder.platform, "machine", return_value="arm64"),
            patch.object(
                builder.subprocess,
                "check_output",
                side_effect=[
                    "Apple clang version 21.0.0 (clang-2100.4.1.1)\n",
                    "@(#)PROGRAM:ld PROJECT:ld-27106.1\n",
                    "26.5\n",
                ],
            ) as query,
        ):
            self.assertEqual(builder.check_host(), "dylib")
        query.assert_called_with(["xcrun", "--show-sdk-version"], text=True)

    def test_unpinned_compiler_and_sdk_are_refused(self):
        base_env = dict(os.environ)
        base_env.pop("MACOSX_DEPLOYMENT_TARGET", None)
        for clang, linker, sdk, deployment in (
            (
                "Apple clang version 20.0.0 (clang-2100.4.1.1)\n",
                "PROJECT:ld-27106.1\n",
                "26.5\n",
                None,
            ),
            (
                "Apple clang version 21.0.0 (clang-2100.0.0.0)\n",
                "PROJECT:ld-27106.1\n",
                "26.5\n",
                None,
            ),
            (
                "Apple clang version 21.0.0 (clang-2100.4.1.1)\n",
                "PROJECT:ld-27000.0\n",
                "26.5\n",
                None,
            ),
            (
                "Apple clang version 21.0.0 (clang-2100.4.1.1)\n",
                "PROJECT:ld-27106.1\n",
                "26.4\n",
                None,
            ),
            (
                "Apple clang version 21.0.0 (clang-2100.4.1.1)\n",
                "PROJECT:ld-27106.1\n",
                "26.5\n",
                "15.0",
            ),
        ):
            env = dict(base_env)
            if deployment is not None:
                env["MACOSX_DEPLOYMENT_TARGET"] = deployment
            with (
                self.subTest(
                    clang=clang, linker=linker, sdk=sdk, deployment=deployment
                ),
                patch.dict(builder.os.environ, env, clear=True),
                patch.object(builder.platform, "system", return_value="Darwin"),
                patch.object(builder.platform, "machine", return_value="arm64"),
                patch.object(
                    builder.subprocess,
                    "check_output",
                    side_effect=[clang, linker, sdk],
                ),
                self.assertRaises(ValueError),
            ):
                builder.check_host()

    def test_run_defaults_macos_deployment_target_on_darwin(self):
        env = dict(os.environ)
        env.pop("MACOSX_DEPLOYMENT_TARGET", None)
        with tempfile.TemporaryDirectory() as directory:
            log = Path(directory) / "env.log"
            with (
                patch.dict(builder.os.environ, env, clear=True),
                patch.object(builder.platform, "system", return_value="Darwin"),
                patch.object(builder.subprocess, "run") as run_mock,
            ):
                builder.run(["/usr/bin/true"], Path(directory), log)
        passed_env = run_mock.call_args.kwargs["env"]
        self.assertEqual(passed_env["MACOSX_DEPLOYMENT_TARGET"], "26.0")

    def test_child_failure_retains_log_and_exit_status(self):
        with tempfile.TemporaryDirectory() as directory:
            log = Path(directory) / "failure.log"
            with self.assertRaises(subprocess.CalledProcessError) as result:
                builder.run(
                    ["/bin/sh", "-c", "echo compiler-failure; exit 19"],
                    Path(directory),
                    log,
                )
            self.assertEqual(result.exception.returncode, 19)
            self.assertIn("compiler-failure", log.read_text())

    def test_native_sources_are_sorted_and_cannot_escape_source_root(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "meson_scripts").mkdir()
            script = root / "meson_scripts/glob_tools_cpp.py"
            script.write_text("print('b.cpp\\na.cpp')\n")
            (root / "a.cpp").write_text("int a;\n")
            (root / "b.cpp").write_text("int b;\n")
            self.assertEqual(
                builder.main_sources(root, Path("/usr/bin/python3")),
                [root / "a.cpp", root / "b.cpp"],
            )
            script.write_text("print('../escape.cpp')\n")
            with self.assertRaises(ValueError):
                builder.main_sources(root, Path("/usr/bin/python3"))

    def test_generator_failure_stops_before_native_compile(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            generators = source / "generation_files"
            generators.mkdir(parents=True)
            (generators / "generate_classes_cpp.py").write_text("pass\n")
            (generators / "generate_class_ids.py").write_text(
                "import sys; assert 'site' not in sys.modules; assert sys.dont_write_bytecode; print('generation refused'); exit(23)\n"
            )
            python_root = root / "python"
            interpreter = python_root / "bin/python3.14"
            interpreter.parent.mkdir(parents=True)
            interpreter.write_text(
                '#!/bin/sh\nif [ "$1" = "-B" ] && [ "$2" = "-I" ]; then echo "3.14.4 arm64"; else exec /usr/bin/python3 "$@"; fi\n'
            )
            interpreter.chmod(0o755)
            for name in ("include/python3.14/Python.h", "lib/libpython3.14.dylib"):
                path = python_root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.touch()
            (source / "py4godot").mkdir()
            output = root / "output/main.dylib"
            output.parent.mkdir()
            output.write_text("previous artifact")
            with (
                patch.object(builder, "check_host", return_value="dylib"),
                patch.object(builder.platform, "machine", return_value="arm64"),
                self.assertRaises(subprocess.CalledProcessError) as result,
            ):
                builder.build(source, python_root, output, 4)
            self.assertEqual(result.exception.returncode, 23)
            self.assertEqual(output.read_text(), "previous artifact")
            logs = output.with_name(output.name + ".build")
            self.assertIn("generation refused", (logs / "generate-00.log").read_text())
            self.assertFalse((logs / "link.log").exists())

    def test_native_compile_failure_keeps_previous_output(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "broken.cpp"
            source.write_text("this is not C++;\n")
            output = root / (
                "main.so" if platform.system() == "Linux" else "main.dylib"
            )
            output.write_text("previous artifact")
            logs = root / "logs"
            logs.mkdir()
            with self.assertRaises(subprocess.CalledProcessError):
                builder.compile_main(root, root / "python", output, logs, [source], 1)
            self.assertEqual(output.read_text(), "previous artifact")
            self.assertIn("error:", (logs / "compile-0000.log").read_text())
            self.assertFalse((logs / "link.log").exists())

    @unittest.skipUnless(platform.system() == "Linux", "requires the Linux linker")
    def test_linux_library_includes_every_unit_and_uses_relative_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            classes = source / "py4godot/cppclasses"
            classes.mkdir(parents=True)
            for i in range(33):
                (classes / f"class{i}.cpp").write_text(
                    f'extern "C" int value{i}() {{ return {i}; }}\n'
                )
            (classes / "generated4_core.cpp").write_text(
                'extern "C" const char* core_file() { return __FILE__; }\n'
            )
            (source / "other.cpp").write_text('extern "C" int other() { return 71; }\n')
            python_root = root / "runtime"
            output = python_root / "bin/main.so"
            output.parent.mkdir(parents=True)
            (python_root / "lib").mkdir()
            (python_root / "lib/libpython3.14.so").touch()
            logs = root / "logs"
            logs.mkdir()
            builder.compile_main(
                source, python_root, output, logs, sorted(source.rglob("*.cpp")), 2
            )
            lib = ctypes.CDLL(str(output))
            for i in range(33):
                self.assertEqual(getattr(lib, f"value{i}")(), i)
            self.assertEqual(lib.other(), 71)
            lib.core_file.restype = ctypes.c_char_p
            self.assertTrue(lib.core_file().endswith(b"/generated4_core.cpp"))
            self.assertNotIn(directory.encode(), output.read_bytes())
            info = subprocess.check_output(["readelf", "-d", str(output)], text=True)
            self.assertIn("[main.so]", info)
            self.assertIn("[$ORIGIN/../lib]", info)

    def test_nil_patch_calls_real_nil_interface_for_both_storage_routes(self):
        patch_file = SCRIPT.parent / "patches/0003-repair-native-nil-construction.patch"
        self.assertTrue(patch_file.exists(), "Native NIL repair patch is missing")
        source = r"""
#include <cassert>
struct PyObject {};
using GDExtensionVariantPtr = void*;
enum GDExtensionVariantType { GDEXTENSION_VARIANT_TYPE_INT };
static void* observed = nullptr;
static void native_nil(void* destination) { observed = destination; }
namespace functions {
auto get_variant_new_nil() { return &native_nil; }
auto get_get_variant_from_type_constructor() {
    return +[](GDExtensionVariantType) { return +[](void*, void*) {}; };
}
}
struct Variant {
    GDExtensionVariantPtr native_ptr;
    void construct_Nil(PyObject* object);
    void construct_Nil_native_ptr(PyObject* object);
};
void Variant::construct_Nil(PyObject* object){
        long long val = 0;
        auto constructor = functions::get_get_variant_from_type_constructor()(GDExtensionVariantType::GDEXTENSION_VARIANT_TYPE_INT);
        constructor(native_ptr, &val);
}
void Variant::construct_Nil_native_ptr(PyObject* object){
        int val = 0;
        auto constructor = functions::get_get_variant_from_type_constructor()(GDExtensionVariantType::GDEXTENSION_VARIANT_TYPE_INT);
        constructor(&native_ptr, &val);
}
int main() {
    int storage = 0;
    Variant value{&storage};
    value.construct_Nil(nullptr);
    assert(observed == &storage);
    observed = nullptr;
    value.construct_Nil_native_ptr(nullptr);
    assert(observed == &value.native_ptr);
}
"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "py4godot/cppcore/Variant.cpp"
            path.parent.mkdir(parents=True)
            path.write_text(source)
            subprocess.run(
                [
                    "patch",
                    "-p1",
                    "--batch",
                    "--forward",
                    "-i",
                    str(patch_file.resolve()),
                ],
                cwd=root,
                check=True,
                capture_output=True,
            )
            executable = root / "nil-check"
            subprocess.run(
                ["c++", "-std=c++17", str(path), "-o", str(executable)],
                check=True,
                capture_output=True,
            )
            subprocess.run([str(executable)], check=True)


@unittest.skipUnless(platform.system() == "Linux", "requires the Linux linker")
class LinuxUtilsBuildTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.source = root / "source"
        self.runtime = root / "runtime"
        self.logs = root / "logs"
        self.logs.mkdir()
        self.main = root / "main.so"
        self.utils = root / "utils.so"
        module = self.source / "py4godot/utils/utils.cpp"
        module.parent.mkdir(parents=True)
        module.write_text(
            'extern "C" int bridge_value();\n'
            'extern "C" int runtime_value();\n'
            'extern "C" const char* module_file() { return __FILE__; }\n'
            'extern "C" int probe() { return bridge_value() + runtime_value(); }\n'
        )
        self.bridge = self.source / "bridge.cpp"
        self.bridge.write_text('extern "C" int bridge_value() { return 20; }\n')
        python = self.runtime / "lib/libpython3.14.so"
        python.parent.mkdir(parents=True)
        subprocess.run(
            ["g++", "-shared", "-fPIC", "-x", "c++", "-", "-o", str(python)],
            input='extern "C" int runtime_value() { return 22; }\n',
            text=True,
            check=True,
        )

    def build(self):
        builder.compile_main(
            self.source,
            self.runtime,
            self.main,
            self.logs,
            [self.bridge],
            1,
            utils_output=self.utils,
        )

    def test_installed_utils_loads_main_and_python_using_relative_paths(self):
        self.build()
        info = subprocess.check_output(["readelf", "-d", str(self.utils)], text=True)
        self.assertIn("[py4godot#utils#utils.so]", info)
        self.assertIn("[main.so]", info)
        self.assertIn("[libpython3.14.so]", info)
        self.assertNotIn(bytes(self.source.parent), self.utils.read_bytes())
        installed = (
            self.runtime / "lib/python3.14/site-packages/py4godot/utils/utils.so"
        )
        installed.parent.mkdir(parents=True)
        (self.runtime / "bin").mkdir()
        self.main.replace(self.runtime / "bin/main.so")
        self.utils.replace(installed)
        # A previous test may have loaded a different main.so with the same
        # SONAME. Force the loader to resolve this fixture's relative paths.
        result = subprocess.check_output(
            [
                sys.executable,
                "-I",
                "-c",
                "import ctypes, sys; print(ctypes.CDLL(sys.argv[1]).probe())",
                str(installed),
            ],
            text=True,
        )
        self.assertEqual(result.strip(), "42")

    def test_utils_link_failure_keeps_both_previous_libraries(self):
        self.main.write_bytes(b"previous main")
        self.utils.write_bytes(b"previous utils")
        self.bridge.write_text('extern "C" int incompatible() { return 0; }\n')
        with self.assertRaises(subprocess.CalledProcessError):
            self.build()
        self.assertEqual(self.main.read_bytes(), b"previous main")
        self.assertEqual(self.utils.read_bytes(), b"previous utils")


if __name__ == "__main__":
    unittest.main()
