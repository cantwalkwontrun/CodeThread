"""Run with py -B -m unittest discover -s tools. No WiX invocation or archives created."""
import io
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import json
import uuid
import zipfile
import warnings
from xml.etree import ElementTree as ET
from release_checks import verify_executable, verify_payload, verify_portable, verify_vsix, file_id


class ReleaseChecks(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.stage = root / "CodeThread"
        self.stage.mkdir()
        self.exe = self.stage / "CodeThread.exe"
        self.payload = root / "extracted"
        self.payload.mkdir()
        self.exe.write_bytes(b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0\x64\x86")

    def test_product_version(self):
        with patch("release_checks.subprocess.check_output", return_value=(
            b'{"ProductName":"CodeThread","OriginalFilename":"CodeThread.exe",'
            b'"ProductVersion":"1.2.3","FileVersion":"1.2.3"}'
        )):
            verify_executable(self.exe, "CodeThread", "1.2.3")
            with self.assertRaises(ValueError):
                verify_executable(self.exe, "CodeThread", "1.2.4")
            self.exe.write_bytes(b"wrong type")
            with self.assertRaises(ValueError):
                verify_executable(self.exe, "CodeThread", "1.2.3")

    def test_installer_payload(self):
        upgrade = uuid.uuid4()
        xml = ET.fromstring('<Wix><StandardDirectory Id="LocalAppDataFolder"><Directory Name="Programs"><Directory Id="INSTALLFOLDER" Name="CodeThread"/></Directory></StandardDirectory></Wix>')
        folder = xml.find(".//Directory[@Id='INSTALLFOLDER']")
        files = self.payload / "File"
        files.mkdir()
        for name, data in [("CodeThread.exe", self.exe.read_bytes()), ("copy.exe", self.exe.read_bytes()), ("notes", b"notes")]:
            ident = file_id(upgrade, name)
            ET.SubElement(ET.SubElement(folder, "Component"), "File", Id=ident, Name=name)
            (self.stage / name).write_bytes(data)
            (files / ident).write_bytes(data)

        def check():
            verify_payload(self.stage, self.payload, xml, upgrade)

        check()
        (files / "extra").write_bytes(b"extra")
        self.assertRaises(ValueError, check)
        (files / "extra").unlink()
        duplicate = files / file_id(upgrade, "copy.exe")
        duplicate.unlink()
        self.assertRaises(ValueError, check)
        duplicate.write_bytes(self.exe.read_bytes())
        item = folder.find("./Component/File")
        item.set("Name", "changed.exe")
        self.assertRaises(ValueError, check)
        item.set("Name", "CodeThread.exe")
        (files / "Program").write_bytes(b"notes")
        (files / file_id(upgrade, "notes")).write_bytes(self.exe.read_bytes())
        self.assertRaises(ValueError, check)

    def test_extension(self):
        meta = dict(version="1", publisher="local", name="bridge", main="./extension.js")
        meta.update(contributes={"commands": [{"command": "bridge.open"}]},
                    activationEvents=["onCommand:bridge.open"],
                    capabilities={"untrustedWorkspaces": {"supported": False}})
        (self.stage / "package.json").write_text(json.dumps(meta))
        (self.stage / "extension.js").write_bytes(b"latest")

        def check(scripts, **changes):
            buf = io.BytesIO()
            with zipfile.ZipFile(buf, "w") as z:
                z.writestr("extension/package.json", json.dumps(meta | changes))
                z.writestr("extension.vsixmanifest", '<Manifest><Identity Id="bridge" Publisher="local" Version="1"/></Manifest>')
                for script in scripts:
                    z.writestr("extension/extension.js", script)
            with zipfile.ZipFile(buf) as z:
                verify_vsix(z, self.stage, "1")

        check([b"latest"])
        for change in [dict(contributes={"commands": []}), dict(activationEvents=[]),
                       dict(capabilities={}), dict(engines={"vscode":"*"})]:
            self.assertRaises(ValueError, check, [b"latest"], **change)
        for scripts in [[], [b"old"], [b"latest", b"latest"]]:
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", UserWarning)
                self.assertRaises(ValueError, check, scripts)
        self.assertRaises(ValueError, check, [b"latest"], main="./other.js")
        self.assertRaises(ValueError, check, [b"latest"], publisher="other")

    def test_portable_content(self):
        archive = Mock()
        archive.namelist.return_value = ["CodeThread/CodeThread.exe"]
        archive.open.return_value = io.BytesIO(self.exe.read_bytes())
        verify_portable(self.stage, archive)
        archive.open.return_value = io.BytesIO(b"different")
        with self.assertRaises(ValueError):
            verify_portable(self.stage, archive)
        archive.namelist.return_value = ["unexpected"]
        with self.assertRaises(ValueError):
            verify_portable(self.stage, archive)
