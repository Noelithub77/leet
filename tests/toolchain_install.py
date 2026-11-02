"""Offline archive-integrity and retry regressions for the private tool installer."""
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import sys
import tempfile
import subprocess
import unittest
from unittest.mock import patch
import zipfile

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("installer", Path(__file__).resolve().parents[1] / "crates/practice/setup/setup-toolchains.py")
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)


class Response(io.BytesIO):
    def __init__(self, payload):
        super().__init__(payload)
        self.headers = {"Content-Length": str(len(payload))}


class ToolInstallTests(unittest.TestCase):
    def test_vscode_reuse_skips_server_downloads(self):
        source = Path(__file__).resolve().parents[1] / "crates/practice/setup"
        spec = importlib.util.spec_from_file_location("editor_installer", source / "setup-tools.py")
        editor = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(editor)
        with patch.dict(os.environ, {"LEET_REUSE_VSCODE_LSP": "1"}):
            with patch.object(editor, "run", side_effect=AssertionError("unexpected install")):
                for language in ["python", "cpp", "c"]:
                    editor.install(Path("unused"), language)
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                (root / "toolchains.json").write_bytes((source / "toolchains.json").read_bytes())
                def archive(root, name, asset):
                    self.assertNotEqual(name, "jdtls")
                    return root / name
                def run(args, *rest):
                    self.assertNotIn("install", args)
                with patch.object(installer, "archive_tool", side_effect=archive), patch.object(installer, "run", side_effect=run):
                    for language in ["go", "java"]:
                        installer.install(root, language)

    def test_existing_system_components_do_not_download_private_replacements(self):
        source = Path(__file__).resolve().parents[1] / "crates/practice/setup"
        tools = {name: "/existing/bin/" + name for name in ["cpp", "c", "go", "java", "javac", "codelldb", "dlv", "java-debug", "debugpy"]}
        import json
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {
            "LEET_EXISTING_TOOLS": json.dumps(tools), "LEET_REUSE_VSCODE_LSP": "1"
        }):
            root = Path(temporary)
            (root / "toolchains.json").write_bytes((source / "toolchains.json").read_bytes())
            with patch.object(installer, "archive_tool", side_effect=AssertionError("unexpected download")), patch.object(installer, "run"):
                for language in ["python", "cpp", "c", "go", "java"]:
                    installer.install(root, language)

    @unittest.skipUnless(os.name == "posix", "Unix bootstrap regression")
    def test_system_python_bootstraps_without_a_portable_runtime_download(self):
        source = Path(__file__).resolve().parents[1] / "crates/practice/setup"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "setup-toolchains.py").write_text("import sys; assert sys.argv[2] == 'go'; print('system bootstrap')")
            result = subprocess.run(["/bin/sh", str(source / "setup-tools.sh"), str(root), "go"],
                env={**os.environ, "LEET_SETUP_PYTHON": sys.executable}, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("system bootstrap", result.stdout)
            self.assertNotIn("Downloading", result.stdout)
            self.assertFalse((root / "python").exists())

    def test_checksum_mismatch_preserves_previous_tool(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            previous = root / "compiler"
            previous.mkdir()
            (previous / "working").write_text("keep")
            asset = {"url": "https://fixture.invalid/compiler.zip", "sha256": "0" * 64, "root": "tool"}
            with patch.object(installer.urllib.request, "urlopen", return_value=Response(b"corrupt")):
                with self.assertRaisesRegex(RuntimeError, "checksum mismatch"):
                    installer.archive_tool(root, "compiler", asset)
            self.assertEqual((previous / "working").read_text(), "keep")
            self.assertFalse((root / ".compiler-previous").exists())

    def test_zip_traversal_cannot_write_outside_staging(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / "bad.zip"
            with zipfile.ZipFile(archive, "w") as output:
                output.writestr("../escaped", "bad")
            stage = root / "stage"
            stage.mkdir()
            with self.assertRaisesRegex(RuntimeError, "Unsafe tool archive path"):
                installer.extract(archive, stage)
            self.assertFalse((root / "escaped").exists())

    def test_verified_tool_is_installed_once_and_can_retry(self):
        payload = io.BytesIO()
        with zipfile.ZipFile(payload, "w") as output:
            output.writestr("tool/bin/compiler", "fixture")
        payload = payload.getvalue()
        asset = {"url": "https://fixture.invalid/compiler.zip", "sha256": hashlib.sha256(payload).hexdigest(), "root": "tool", "executable": "bin/compiler"}
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            with patch.object(installer.urllib.request, "urlopen", return_value=Response(payload)) as fetch:
                installed = installer.archive_tool(root, "compiler", asset)
                self.assertEqual((installed / "bin/compiler").read_text(), "fixture")
                installer.archive_tool(root, "compiler", asset)
                self.assertEqual(fetch.call_count, 1)
            (installed / "bin/compiler").unlink()
            with patch.object(installer.urllib.request, "urlopen", return_value=Response(payload)):
                installer.archive_tool(root, "compiler", asset)
            self.assertTrue((installed / "bin/compiler").is_file())


if __name__ == "__main__":
    unittest.main()
