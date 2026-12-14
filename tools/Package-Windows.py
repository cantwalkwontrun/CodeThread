"""Build local Windows distributions from a release executable and VSIX.
Requires Python 3.11+, WiX v4 and a Windows x64 build. Never installs anything.
"""
from pathlib import Path
import argparse
from xml.etree import ElementTree as ET
import hashlib
import shutil
import subprocess
import tempfile
import tomllib
import uuid
import json
import zipfile

root = Path(__file__).resolve().parents[1]
version = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf8"))["package"]["version"]
name = f"CodeThread-{version}-Windows-x64"
upgrade = uuid.UUID("4a1ce883-8953-454d-8a88-6c6842c6e8a1")
parser = argparse.ArgumentParser()
parser.add_argument("--exe", type=Path, required=True)
parser.add_argument("--vsix", type=Path, required=True)
parser.add_argument("--notices", type=Path, required=True)
parser.add_argument("--wix", default="wix")
parser.add_argument("--out", type=Path, required=True)
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)

def package(stage, temp):
    doc = ET.Element("Wix", xmlns="http://wixtoolset.org/schemas/v4/wxs")
    elem = ET.SubElement
    app = elem(doc,"Package", Name="CodeThread", Manufacturer="CodeThread", Version=version,
               UpgradeCode=str(upgrade), Scope="perUser", Language="1033", InstallerVersion="500")
    elem(app,"MajorUpgrade", DowngradeErrorMessage="A more recent version of CodeThread is installed.")
    elem(app,"MediaTemplate", EmbedCab="yes", CompressionLevel="high")
    elem(app,"Icon",Id="app.ico",SourceFile=str(stage/"assets/CodeThread.ico"))
    elem(app,"Property",Id="ARPPRODUCTICON",Value="app.ico")
    elem(app,"Property",Id="ARPURLINFOABOUT",Value="https://github.com/cantwalkwontrun/CodeThread")
    local=elem(app,"StandardDirectory",Id="LocalAppDataFolder")
    programs=elem(local,"Directory",Id="Apps",Name="Programs")
    install=elem(programs,"Directory",Id="INSTALLFOLDER",Name="CodeThread Studio")
    menu=elem(app,"StandardDirectory",Id="ProgramMenuFolder")
    feature=elem(app,"Feature",Id="Complete",Title="CodeThread",Level="1")

    def component(directory, key):
        identity=uuid.uuid5(upgrade,key)
        cid="C"+identity.hex
        node=elem(directory,"Component",Id=cid,Guid=str(identity))
        elem(node,"RegistryValue", Root="HKCU",Key=r"Software\CodeThread\Components",
             Name=cid,Type="integer",Value="1",KeyPath="yes")
        elem(feature,"ComponentRef",Id=cid)
        return node

    def files(directory, path):
        for file in sorted(path.iterdir()):
            rel=file.relative_to(stage).as_posix()
            if file.is_dir():
                sub=elem(directory,"Directory",Id="D"+uuid.uuid5(upgrade,rel).hex,Name=file.name)
                files(sub,file)
            else:
                comp=component(directory,rel)
                ident="Program" if rel=="CodeThread.exe" else "F"+uuid.uuid5(upgrade,rel).hex
                elem(comp,"File",Id=ident,Source=str(file),Name=file.name)
        cleanup=component(directory,"cleanup/"+str(path.relative_to(stage)))
        elem(cleanup,"RemoveFolder",Id="Clean"+directory.get("Id"),On="uninstall")

    files(install,stage)
    short=component(menu,"shortcut")
    elem(short,"Shortcut",Id="Start",Name="CodeThread Studio",Description="CodeThread",
         Target="[#Program]",WorkingDirectory="INSTALLFOLDER",Icon="app.ico")
    source=temp/"app.wxs"
    ET.ElementTree(doc).write(source,encoding="utf-8",xml_declaration=True)
    target=out/(name+".msi")
    subprocess.run([args.wix,"build","-arch","x64","-pdbtype","none","-o",target,source],cwd=temp,check=True)
    return target

with tempfile.TemporaryDirectory() as td:
    temp=Path(td)
    stage=temp/"CodeThread"
    stage.mkdir()
    with zipfile.ZipFile(args.vsix) as z:
        if json.loads(z.read("extension/package.json"))["version"] != version or z.testzip():
            raise ValueError("Invalid extension or version mismatch")
    if args.vsix.resolve().parent != out:
        shutil.copyfile(args.vsix,out/args.vsix.name)
    items = ["README.md","LICENSE","Obsidian.json",
        "assets/CodeThread-banner.svg","assets/CodeThread-logo.svg","assets/CodeThread.ico",
        "assets/CodeThread.png","assets/CodeThread.svg","assets/Obsidian.png","assets/Tray-16.png",
        "assets/Tray.svg","assets/palettes.txt","examples/Automated-Motion.json",
        "examples/Camera-Path.json","examples/Camera-Sweep.json","examples/CodeThread-source.json",
        "examples/Motion-Studio.json","examples/Director.json","examples/sample-trace.json",
        "ide/neovim/plugin/codethread.lua","ide/vscode/LICENSE","ide/vscode/README.md",
        "ide/vscode/extension.js","ide/vscode/icon.png","ide/vscode/package.json"]
    for item in items:
        source=root/item
        if source.resolve()!=source or not source.is_file():
            raise ValueError(f"Unexpected bundle input {item}")
        (stage/item).parent.mkdir(parents=True,exist_ok=True)
        shutil.copyfile(source,stage/item)
    shutil.copyfile(args.exe,stage/"CodeThread.exe")
    shutil.copyfile(args.vsix,stage/f"CodeThread-VSCode-{version}.vsix")
    shutil.copyfile(args.notices,stage/"THIRD-PARTY-NOTICES.txt")
    installer=package(stage,temp)
    (stage/"portable.flag").write_text("Keep this file to store settings in Data next to CodeThread.exe.\n")
    archive=out/(name+"-Portable.zip")
    with zipfile.ZipFile(archive,"w",zipfile.ZIP_DEFLATED,compresslevel=8) as z:
        for f in sorted(stage.rglob("*")):
            if f.is_file():
                z.write(f,f.relative_to(temp).as_posix())
    with zipfile.ZipFile(archive) as z:
        assert z.testzip() is None
    sums=out/f"CodeThread-{version}-SHA256SUMS.txt"
    sums.write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n"
                            for p in [installer,archive,args.vsix]),encoding="utf8")
    print(sums.read_text())
