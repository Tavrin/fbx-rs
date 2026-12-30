# FBX Inspector for the browser

Load a local binary or ASCII FBX, inspect scene counts, sample a pose and
rotate a preview. The example runs the ordinary Rust loader in a WebAssembly
worker. The page generates a terrain tile as ASCII FBX and loads it through
the same path as your file. You can download the tile for other importers.

[Open the live inspector](https://tavrin.github.io/fbx-rs/) or
[download the offline ZIP](https://tavrin.github.io/fbx-rs/FBX-Inspector.zip).
Extract it, run `python3 serve.py` in the extracted `FBX-Inspector` folder
and open the loopback address it prints. Press Ctrl+C to stop the server.

CI builds and tests the example before packaging the ZIP. Both the
website and its download update after the browser and Rust checks pass
on a push to `main`. To reproduce the ZIP locally, run `python3 package.py`
after the build or the browser tests.

## Build from source

From the repository root, with stable Rust, Bash and Python 3 installed:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.114 --locked
cd examples/browser
bash build.sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory site
```

Open [localhost](http://127.0.0.1:8000). Drop a file or select **Open FBX**.
Drag the preview or focus it and use the arrow keys. This directory has its
own Cargo workspace and lockfile. The loader's normal dependency tree stays
the same. Serve the static files over HTTP with `application/wasm` for the
module. No external asset URLs are fetched. The build drops the optional
WASM name section from the served module. For symbolic stack traces, omit
`--remove-name-section` in `build.sh` and rebuild.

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
`previewError` for partial results. Extend [the adapter](src/lib.rs) for
specific mesh attributes, transforms or full diagnostics.

The sample caps files at 64 MiB, sets 256 MiB each for allocation and
decompression budgets and stops the worker after 60 seconds. Those budgets
apply to the loader. The browser also holds the file, a JS byte array,
WebAssembly memory and display data. The preview samples at most 20,000
triangles from the largest mesh. It uses height colors, local positions and
a per-pixel depth buffer. Very dense overlaps can reduce preview resolution. Pose evaluation is
separate from display. Scene counts cover all meshes.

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
fixtures with a skin and animation, the sample preview and controls,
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
