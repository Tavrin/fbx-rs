# FBX Inspector for the browser

Explore the scene hierarchy of a binary or ASCII FBX, select a mesh or
instance and inspect its material assignments. Scrub or play a clip to
read evaluated node transforms and preview rigid, skinned and blend-shape motion. The example runs
the ordinary Rust loader in a WebAssembly worker in your browser.

Try **Terrain** for a static, closed landscape or **Turbine** for two meshes,
three materials and two animation clips. **Sail** combines two bones and a
blend shape in one mesh. **Twist** rotates the same cylinder with linear,
dual-quaternion and 50% blended skinning. Move the time slider to one
second and switch between meshes to see how each method affects the
radius during a 160° twist. All four generate ASCII FBX and load it through
the same importer as your files. Download the selected
sample from the link below the preview.

## Run locally

From the repository root, with stable Rust, Bash and Python 3 installed:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.114 --locked
cd examples/browser
bash build.sh
python3 package.py
python3 -m http.server 8000 --bind 127.0.0.1 --directory site
```

Open [localhost](http://127.0.0.1:8000). Drop a file or select **Open FBX**.
Drag the preview or focus it and use the arrow keys. This directory has its
own Cargo workspace and lockfile. The loader's normal dependency tree stays
the same. Serve the static files over HTTP with `application/wasm` for the
module. No external asset URLs are fetched. The build drops the optional
WASM name section from the served module. For symbolic stack traces, omit
`--remove-name-section` in `build.sh` and rebuild.

## Share the offline version

`python3 package.py` creates `site/FBX-Inspector.zip` with the compiled
WebAssembly module, all local assets, notices and a Python launcher.
Open the extracted `FBX-Inspector.html` directly in a modern browser.
The file contains the WebAssembly module, worker code, samples and notices.
You can share that HTML file by itself. For browsers that restrict local
files, run `python3 serve.py` inside the extracted `FBX-Inspector` folder
and open the printed loopback address. Test the single file in Chromium
with `node check.mjs --offline --repeats 1` after installing Playwright.
The test disables network access and runs the same import and pose checks.

## Inspect a scene

1. Filter **Hierarchy** by name or type and select a node. Parent and child
   transforms stay separate, including generated scale helpers. **Mesh**
   selects the first listed instance of a geometry. Use the hierarchy to
   choose a different instance. A node without a mesh still has a pose.
2. Use **Material IDs** to switch between height colors and slot colors.
   Select a slot below the viewport to highlight it. Select it again to
   show all slots. Names follow the selected instance's material connections,
   falling back to the geometry table for a node without materials.
   Triangle and face counts cover the full mesh. Colors identify slots and
   repeat every six slots. The example does not evaluate material shaders.
3. Choose a clip, drag the time slider or press **Play**. The worker calls
   `Scene::evaluate` at each requested time in seconds. **Node pose** shows
   local translation, quaternion, scale and world position. Rigid meshes
   use the evaluated geometry-to-world matrix, with a fixed frame so you
   can see translation and scale. Use **Reset view** to recenter.
4. **Skin** and **Blend shapes** use `Scene::deformed_positions` with
   the same pose as the transform readout. The mesh animates in world
   space. **Node pose only** and a notice indicate fallback to the
   original local vertices, for example when a cluster lacks a bone.
   The preview shows one mesh instance at a time.

## Use it in another page

Copy the generated `site/` folder and add an input such as
`<input id="model" type="file" accept=".fbx">` to your page. In a module:

```js
import { readScene } from "./site/load.js";

document.querySelector("#model").addEventListener("change", async event => {
  const file = event.target.files[0];
  if (!file) return;
  try {
    const { result, points } = await readScene(file);
    console.log(result.meshes, result.triangles, result.poseNodes);
    // Each group of nine floats is a triangle in local space, XYZ per corner.
    console.log(points.length / 9);
  } catch (error) {
    console.error(error.message);
  }
});
```

`readScene(file, signal)` accepts a `File` or `Blob` and an optional
`AbortSignal`. A fresh worker loads the file, calls `Scene::evaluate` at the
first stack's midpoint or in the default pose, copies results and exits.
The summary includes warning and unsupported counts. Check `poseError` and
`previewError` for partial results.

For interactive inspection import `openInspector` from the same module.
It keeps one worker alive with the loaded scene. Send one request at a
time and close the session in a `finally` block. The page cancels the old
session when switching files and coalesces rapid slider changes.

```js
import { openInspector } from "./site/load.js";

async function sampleFirstMesh(file) {
  const session = await openInspector(file);
  try {
    const node = session.catalog.nodes.find(n => n.mesh >= 0);
    if (!node) return;
    const take = session.catalog.clips[0];
    const request = { node: node.id, mesh: node.mesh, geometry: true,
      clip: take ? 0 : undefined, time: take?.begin ?? 0 };
    const { points, slots, geometry, pose, poseError, deformed, deformError } = await session.inspect(request);
    console.log(points, slots, geometry?.slots, pose, poseError, deformed, deformError);
    // Set geometry to false for subsequent pose samples on this selection.
  } finally {
    session.close();
  }
}
```

For skinned or blend-shape meshes, `deformed` gives world-space triangle
corners in the same order as the local `points`. It updates even when
`geometry` is false. Use the original local points if `deformError` is set.
`slots` gives one material slot per sampled triangle. The pose array contains
local translation (3 values), rotation (4), scale (3), world position (3)
and the geometry-to-world affine matrix (12, column-major).
See [the adapter](src/lib.rs) and [the page controller](web/scene.js).

The sample caps files at 64 MiB, sets 256 MiB each for allocation and
decompression budgets and stops the worker if a request exceeds 60 seconds.
Those budgets apply to the loader. The browser also holds the file, a JS
byte array, WebAssembly memory and display data. The page lists up to
10,000 nodes, 5,000 meshes, 256 clips and 256 slots per mesh, with names
up to 128 characters. Scene totals cover the complete import.

The preview samples at most 20,000 triangles from the selected mesh.
A small material part may be absent from the sample. The renderer uses
a per-pixel depth buffer. Very dense overlaps can reduce preview resolution.
The one-shot `readScene` API always previews the largest mesh in local space.

## Measure an import

In `examples/browser` after building, with Node.js 22:

```sh
npm install --ignore-scripts --no-save --no-package-lock playwright@1.58.2
npx playwright install chromium
node check.mjs
# Optionally include your files and save an image of the sample.
node check.mjs --repeats 7 --screenshot sample.png character.fbx vehicle.fbx
```

CI runs this check in headless Chromium. It exercises ASCII and binary
fixtures with a skin and animation, depth and winding, per-instance
assignments, both turbine clips, rigid motion, three twist radii at the midpoint, worker cancellation,
a narrow viewport, failed imports and recovery. No GPU is required.
The script prints the browser version and a `metric` JSON record per file,
including its base name. Keep the output private for confidential inputs.

- `build.sh` prints raw and gzip level 9 sizes of the WASM module and JS glue.
- `samples` and `median` give milliseconds for the JS-to-WASM copy and
  `load_with_limits`. The timer excludes file reads, worker startup, module
  initialization, evaluation, preview and cleanup. One warmup precedes five
  measured imports by default, each in a fresh worker. Very small imports
  may be below the browser timer's resolution.
- `initial`, `loaded` and `displayed` are WebAssembly linear memory capacity
  in bytes after initialization, after import and after evaluation plus
  preview extraction. Capacity grows in 64 KiB pages and includes free
  allocator space. JS heap, browser process memory and live Rust allocations
  are separate quantities.
- For native measurements see [Load performance](../../docs/LOAD-PERFORMANCE.md).
