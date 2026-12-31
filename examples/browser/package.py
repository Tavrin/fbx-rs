"""Bundle the same static files checked in Chromium, plus notices and a launcher."""
import base64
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

def single_file():
    """Use the same compiled modules on file://, without a network or server."""
    def source(name):
        return files["site/" + name].decode()

    def change(text, before, after):
        if text.count(before) != 1:
            raise SystemExit("Check the offline entry point for " + before)
        return text.replace(before, after)

    # Every substitution is made on a known asset at package time. User
    # input is passed to the existing worker as a File, as on the hosted site.
    # Keep worker dependencies inside its own module. A local file and
    # its worker may have different opaque origins in the browser.
    portable = here / "target/portable"
    glue = (portable / "fbx_browser.js").read_text()
    binary = files["site/fbx_browser_bg.wasm"]
    if (portable / "fbx_browser_bg.wasm").read_bytes() != binary:
        raise SystemExit("Rebuild both Inspector targets from the same WebAssembly module")
    wasm = base64.b64encode(binary).decode()
    worker = change(source("worker.js"), 'import init, { import_fbx } from "./fbx_browser.js";',
                    glue + '\nconst { import_fbx } = wasm_bindgen;')
    worker = change(worker, "await init()",
                    'await wasm_bindgen({module_or_path:Uint8Array.from(atob("' + wasm + '"), c=>c.charCodeAt(0))})')
    loader = change(source("load.js"), 'new URL("./worker.js", import.meta.url), { type: "module" }', '"@worker"')
    scene = change(source("scene.js"), '"./preview.js"', '"fbx-preview"')
    assets = dict(
        worker=worker, loader=loader,
        demo=source("demo.js"), preview=source("preview.js"), scene=scene,
        notices=source("notices.txt"),
    )
    # Blob URLs stay available for the lifetime of the page, including each
    # new worker opened by the file picker. An import map keeps module scopes.
    boot = r"""<script>
{
  const a = @assets;
  const url = (s,type="text/javascript") => URL.createObjectURL(new Blob([s],{type}));
  const worker = url(a.worker);
  const preview = url(a.preview);
  const map = document.createElement("script");
  map.type = "importmap";
  map.textContent = JSON.stringify({imports:{
    "./demo.js":url(a.demo), "./load.js":url(a.loader.replace("@worker",worker)),
    "./scene.js":url(a.scene), "./preview.js":preview, "fbx-preview":preview
  }});
  document.head.append(map);
  const notices = url(a.notices,"text/plain;charset=utf-8");
  document.addEventListener("DOMContentLoaded", () => {
    document.getElementById("licenses").href = notices;
  });
}
</script>
"""
    boot = change(boot, "@assets", json.dumps(assets, separators=(",", ":")).replace("<", r"\u003c"))
    html = change(source("index.html"), '<link rel="stylesheet" href="./style.css">',
                  '<style>' + source("style.css") + '</style>')
    html = change(html, 'href="./notices.txt"', 'id="licenses" download="notices.txt"')
    html = change(html, '<script type="module" src="./app.js"></script>',
                  boot + '<script type="module">\n' + source("app.js") + '</script>')
    return html.encode()


files["FBX-Inspector.html"] = single_file()
(site / "FBX-Inspector.html").write_bytes(files["FBX-Inspector.html"])

with zipfile.ZipFile(archive, "w") as bundle:
    for name, data in files.items():
        entry = zipfile.ZipInfo("FBX-Inspector/" + name)
        bundle.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
with zipfile.ZipFile(archive) as bundle:
    for name, data in files.items():
        if bundle.read("FBX-Inspector/" + name) != data:
            raise SystemExit(f"Archive verification failed for {name}")
print(f"Verified {len(files)} files in {archive.name} ({archive.stat().st_size} bytes)")
