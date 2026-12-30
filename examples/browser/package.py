"""Bundle the same static files checked in Chromium, plus notices and a launcher."""
import json
from pathlib import Path
import subprocess
import zipfile

here = Path(__file__).resolve().parent
repo = here.parents[1]
site = here / "site"
archive = site / "FBX-Inspector.zip"
files = {}
for path in sorted((here / "web").iterdir()):
    if path.read_bytes() != (site / path.name).read_bytes():
        raise SystemExit(f"Rebuild the site before packaging {path.name}")
    files["site/" + path.name] = path.read_bytes()
for name in ["fbx_browser.js", "fbx_browser_bg.wasm"]:
    files["site/" + name] = (site / name).read_bytes()
for name in ["serve.py", "README.txt"]:
    files[name] = (here / name).read_bytes()
for name in ["LICENSE-APACHE", "LICENSE-MIT", "THIRD-PARTY.md", "reference/LICENSE-ufbx"]:
    files["notices/" + name] = (repo / name).read_bytes()

metadata = subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=here
)
for package in json.loads(metadata)["packages"]:
    if package["source"] is None:
        continue
    root = Path(package["manifest_path"]).parent
    licenses = sorted(p for p in root.glob("LICENSE*") if p.is_file())
    if not licenses:
        raise SystemExit("Missing license for " + package["name"])
    for license_path in licenses:
        files[f"notices/{root.name}/{license_path.name}"] = license_path.read_bytes()
revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=here).strip()
files["README.txt"] += b"\nSource revision " + revision + b"\n"
# Leave notices accessible to users of the hosted JS and WASM as well.
(site / "notices.txt").write_bytes(b"\n".join(
    name.encode() + b"\n\n" + data for name, data in files.items() if name.startswith("notices/")
))
files["site/notices.txt"] = (site / "notices.txt").read_bytes()
with zipfile.ZipFile(archive, "w") as bundle:
    for name, data in files.items():
        entry = zipfile.ZipInfo("FBX-Inspector/" + name)
        bundle.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
with zipfile.ZipFile(archive) as bundle:
    for name, data in files.items():
        if bundle.read("FBX-Inspector/" + name) != data:
            raise SystemExit(f"Archive verification failed for {name}")
print(f"Verified {len(files)} files in {archive.name} ({archive.stat().st_size} bytes)")
