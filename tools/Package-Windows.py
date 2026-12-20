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
import time
import tomllib
import uuid
import zipfile
from release_checks import verify_executable, verified_notices, verify_payload, verify_portable, verify_vsix, file_id

root = Path(__file__).resolve().parents[1]
manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf8"))
version = manifest["package"]["version"]
product = manifest["bin"][0]["name"]
if product != "CodeThread":
    raise ValueError("The Windows app and its shortcuts must be named CodeThread")
name = f"{product}-{version}-Windows-x64"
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
    app = elem(doc,"Package", Name=product, Manufacturer=product, Version=version,
               UpgradeCode=str(upgrade), Scope="perUser", Language="1033", InstallerVersion="500")
    elem(app,"MajorUpgrade", Schedule="afterInstallInitialize",
         # Allow refreshed packages to replace the same public version.
         AllowSameVersionUpgrades="yes",
         DowngradeErrorMessage="A more recent version of CodeThread is installed.")
    elem(app,"MediaTemplate", EmbedCab="yes", CompressionLevel="high")
    elem(app,"Icon",Id="app.ico",SourceFile=str(stage/"assets/CodeThread.ico"))
    elem(app,"Property",Id="ARPPRODUCTICON",Value="app.ico")
    elem(app,"Property",Id="ARPURLINFOABOUT",Value="https://github.com/cantwalkwontrun/CodeThread")
    local=elem(app,"StandardDirectory",Id="LocalAppDataFolder")
    programs=elem(local,"Directory",Id="Apps",Name="Programs")
    install=elem(programs,"Directory",Id="INSTALLFOLDER",Name=product)
    menu=elem(app,"StandardDirectory",Id="ProgramMenuFolder")
    desktop=elem(app,"StandardDirectory",Id="DesktopFolder")
    feature=elem(app,"Feature",Id="Complete",Title=product,Level="1")

    def component(directory, key):
        # Component identities follow the destination path, not the version.
        identity=uuid.uuid5(upgrade,product+"/"+key)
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
                ident=file_id(upgrade,rel)
                elem(comp,"File",Id=ident,Source=str(file),Name=file.name)
        cleanup=component(directory,"cleanup/"+str(path.relative_to(stage)))
        elem(cleanup,"RemoveFolder",Id="Clean"+directory.get("Id"),On="uninstall")

    files(install,stage)
    for folder, shortcut_id in [(menu, "Start"), (desktop, "Desktop")]:
        short=component(folder,"shortcut/"+shortcut_id)
        elem(short,"Shortcut",Id=shortcut_id,Name=product,Description=product,
             Target="[#Program]",WorkingDirectory="INSTALLFOLDER",Icon="app.ico")
    source=temp/"app.wxs"
    ET.ElementTree(doc).write(source,encoding="utf-8",xml_declaration=True)
    target=out/(name+".msi")
    subprocess.run([args.wix,"build","-arch","x64","-pdbtype","none","-o",target,source],cwd=temp,check=True)
    # Verify the compiled MSI, including where Windows will place each link.
    check = temp/"verify.wxs"
    extracted=temp/"payload"
    subprocess.run([args.wix,"msi","decompile",target,"-o",check,"-x",extracted],cwd=temp,check=True)
    tree = ET.parse(check)
    verify_payload(stage,extracted,tree,upgrade)
    for selector in ("Package", "Directory[@Id='INSTALLFOLDER']", "File[@Id='Program']"):
        expected = product + (".exe" if selector.startswith("File") else "")
        if tree.find(".//{*}"+selector).get("Name") != expected:
            raise ValueError(f"Unexpected CodeThread installer name for {selector}")
    if tree.find(".//{*}Package").get("Version") != version:
        raise ValueError("MSI version mismatch")
    links = tree.findall(".//{*}Shortcut")
    if (len(links) != 2 or {link.get("Directory") for link in links} != {"ProgramMenuFolder", "DesktopFolder"}
            or any(link.get("Name") != product or link.get("Target") != "[#Program]"
                   or link.get("WorkingDirectory") != "INSTALLFOLDER" for link in links)):
        raise ValueError("Expected one CodeThread shortcut in Start and one on the desktop")
    return target

with tempfile.TemporaryDirectory() as td:
    temp=Path(td)
    stage=temp/"CodeThread"
    stage.mkdir()
    with zipfile.ZipFile(args.vsix) as z:
        verify_vsix(z,root/"ide/vscode",version)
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
    verify_executable(stage/"CodeThread.exe",product,version)
    (stage/"THIRD-PARTY-NOTICES.txt").write_text(verified_notices(root,args.notices), encoding="utf8")
    # Both distributions carry the same identity. Repacking identical files
    # with different archive timestamps does not count as an application update.
    payload = hashlib.sha256()
    for path in sorted(stage.rglob("*")):
        if path.is_file():
            payload.update(path.relative_to(stage).as_posix().encode("utf8") + bytes(1))
            payload.update(hashlib.sha256(path.read_bytes()).digest())
    build = f"# CodeThread-build {version} {time.time_ns()} {payload.hexdigest()}"
    (stage/"CodeThread-build.txt").write_text(build+"\n", encoding="ascii")
    installer=package(stage,temp)
    (stage/"portable.flag").write_text("Keep this file to store settings in Data next to CodeThread.exe.\n")
    archive=out/(name+"-Portable.zip")
    with zipfile.ZipFile(archive,"w",zipfile.ZIP_DEFLATED,compresslevel=8) as z:
        for f in sorted(stage.rglob("*")):
            if f.is_file():
                z.write(f,f.relative_to(temp).as_posix())
    with zipfile.ZipFile(archive) as z:
        verify_portable(stage,z)
    sums=out/f"CodeThread-{version}-SHA256SUMS.txt"
    sums.write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n"
                            for p in [installer,archive,args.vsix]) + build + "\n",encoding="utf8")
    print(sums.read_text())
