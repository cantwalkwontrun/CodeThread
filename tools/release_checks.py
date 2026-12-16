"""Read-only verification helpers for the CodeThread Windows distribution."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tomllib
import uuid
from xml.etree import ElementTree as ET

def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").digest()


def verify_executable(exe, product, version):
    # Inspect version resources without executing the input file.
    with exe.open("rb") as f:
        if f.read(2) != b"MZ":
            raise ValueError("Expected a Windows executable")
        f.seek(60)
        f.seek(int.from_bytes(f.read(4), "little"))
        if f.read(6) != b"PE\0\0\x64\x86":
            raise ValueError("Expected an x64 PE executable")
    command = (
        "$v=[System.Diagnostics.FileVersionInfo]::GetVersionInfo($env:CT_VERIFY_EXE);"
        "$v | Select-Object ProductName,OriginalFilename,ProductVersion,FileVersion "
        "| ConvertTo-Json -Compress"
    )
    result = subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command],
        env={**os.environ, "CT_VERIFY_EXE": str(exe.resolve())},
    )
    expected = dict(ProductName=product, OriginalFilename=product + ".exe",
                    ProductVersion=version, FileVersion=version)
    if json.loads(result) != expected:
        raise ValueError(f"Expected {product} {version} version resources")


def verified_notices(root, notices):
    # Font and rasteriser terms may be missing from generated crate notices.
    # Read verbatim copies from the archives whose hashes Cargo.lock pins.
    data = notices.read_text(encoding="utf-8-sig")
    packages = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf8"))["package"]
    cache = Path(os.getenv("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache"
    licenses = {
        "epaint_default_fonts": ["fonts/Hack-Regular.txt", "fonts/UFL.txt",
                                 "fonts/OFL.txt", "fonts/emoji-icon-font-mit-license.txt",
                                 "fonts/egui-icons.txt"],
        "arrayref": ["LICENSE"],
        "strict-num": ["LICENSE"],
        "tinyvec": ["LICENSE-MIT.md"],
        "harfrust": ["LICENSE"],
        "unicode-bidi": ["LICENSE-MIT"],
        "unicode-normalization": ["LICENSE-MIT"],
        "unicode-segmentation": ["LICENSE-MIT"],
        "tiny-skia": ["LICENSE"],
        "tiny-skia-path": ["LICENSE"],
    }
    licence_sources = {}
    for package in packages:
        name = package["name"]
        label = name + "-" + package["version"]
        if name == "skrifa" and label not in data:
            raise ValueError(f"Missing notices for {label}")
        if name not in licenses:
            continue
        archive = next((p for p in cache.glob(f"*/{label}.crate")
                        if digest(p).hex() == package["checksum"]), None)
        if archive is None:
            raise ValueError(f"Need the Cargo.lock-verified crate archive for {label}")
        if label not in data:
            data += f"\n\n{label}\n"
        with tarfile.open(archive, "r:gz") as crate:
            for filename in licenses[name]:
                text = crate.extractfile(f"{label}/{filename}").read().decode("utf-8-sig")
                text = text.replace("\r\n", "\n").strip()
                if not text:
                    raise ValueError(f"Empty licence for {label}/{filename}")
                if text not in data:
                    data += f"\n\n{label} / {filename}\n\n{text}\n"
                elif text in licence_sources and label != licence_sources[text]:
                    line = f"{label} uses the same licence as {licence_sources[text]}."
                    if line not in data:
                        data += f"\n{line}\n"
                licence_sources.setdefault(text, label)
    return data


def file_id(upgrade, relative):
    return "Program" if relative == "CodeThread.exe" else "F" + uuid.uuid5(upgrade, relative).hex


def verify_payload(stage, extracted, tree, upgrade):
    """Match every WiX cabinet ID to its exact installed destination."""
    expected = {}
    for file in stage.rglob("*"):
        if file.is_file():
            rel = file.relative_to(stage).as_posix()
            expected[file_id(upgrade, rel)] = (rel, file)
    root = tree.find(".//{*}StandardDirectory[@Id='LocalAppDataFolder']/"
                     "{*}Directory[@Name='Programs']/{*}Directory[@Id='INSTALLFOLDER']")
    if root is None or root.get("Name") != stage.name:
        raise ValueError("Unexpected MSI install directory")

    def entries(folder, prefix=""):
        for component in folder.findall("{*}Component"):
            if component.get("Directory") is not None:
                raise ValueError("Unexpected MSI component directory override")
            for item in component.findall("{*}File"):
                yield item.get("Id"), prefix + item.get("Name", "")
        for child in folder.findall("{*}Directory"):
            yield from entries(child, prefix + child.get("Name", "") + "/")

    actual = list(entries(root))
    if (len(tree.findall(".//{*}File")) != len(expected)
            or len(actual) != len(expected)
            or dict(actual) != {key: value[0] for key, value in expected.items()}):
        raise ValueError("Unexpected MSI file IDs or destinations")
    contents = {p.relative_to(extracted).as_posix() for p in extracted.rglob("*") if p.is_file()}
    paths = {"File/" + ident for ident in expected}
    # WiX extracts the separate ARP icon alongside files from the cabinet.
    if "Icon/app.ico" in contents:
        if digest(extracted / "Icon/app.ico") != digest(stage / "assets/CodeThread.ico"):
            raise ValueError("Unexpected MSI icon")
        contents.remove("Icon/app.ico")
    if contents != paths:
        raise ValueError("Missing or unexpected MSI payload files")
    for ident, (rel, source) in expected.items():
        if digest(extracted / "File" / ident) != digest(source):
            raise ValueError(f"MSI payload mismatch for {rel}")


def verify_vsix(archive, source, version):
    names = archive.namelist()
    if len(names) != len({n.replace(chr(92), "/").casefold() for n in names}):
        raise ValueError("Duplicate VSIX entries")
    required = {"extension/package.json", "extension/extension.js", "extension.vsixmanifest"}
    allowed = required | {"[Content_Types].xml", "extension/icon.png",
                          "extension/LICENSE.txt", "extension/readme.md"}
    if set(names) - allowed:
        raise ValueError("Unexpected VSIX entries")
    if not required.issubset(names) or archive.testzip():
        raise ValueError("Missing or damaged VSIX entries")
    expected = json.loads((source / "package.json").read_text(encoding="utf8"))
    meta = json.loads(archive.read("extension/package.json"))
    identity = ET.fromstring(archive.read("extension.vsixmanifest")).find(".//{*}Identity")
    if (meta.get("version") != version or expected.get("version") != version
            or any(meta.get(k) != expected[k] for k in ("name", "publisher", "main"))
            or meta["main"] != "./extension.js" or identity is None
            or identity.get("Id") != meta["name"] or identity.get("Publisher") != meta["publisher"]
            or identity.get("Version") != version):
        raise ValueError("Wrong VSIX identity, version or entry point")
    for key in ("contributes", "activationEvents", "capabilities", "engines"):
        if meta.get(key) != expected.get(key):
            raise ValueError(f"VSIX {key} differs from staged source")
    if archive.read("extension/extension.js") != (source / "extension.js").read_bytes():
        raise ValueError("VSIX extension.js differs from staged source")


def verify_portable(stage, archive):
    expected = {p.relative_to(stage.parent).as_posix(): p for p in stage.rglob("*") if p.is_file()}
    if sorted(archive.namelist()) != sorted(expected):
        raise ValueError("Unexpected ZIP contents")
    for name, f in expected.items():
        with archive.open(name) as stream:
            if hashlib.file_digest(stream, "sha256").digest() != digest(f):
                raise ValueError(f"ZIP payload mismatch for {name}")
