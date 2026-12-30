// Real browser smoke test and measurement harness. Run after bash build.sh.
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { basename, extname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
const { chromium } = createRequire(import.meta.url)("playwright");
const { values, positionals } = parseArgs({
  options: { screenshot: { type: "string" }, repeats: { type: "string", default: "5" } },
  allowPositionals: true,
});
const repeats = Number(values.repeats);
assert(Number.isInteger(repeats) && repeats > 0 && repeats <= 100);
const here = fileURLToPath(new URL(".", import.meta.url));
const types = { ".wasm":"application/wasm", ".js":"text/javascript", ".html":"text/html", ".css":"text/css" };
const assets = new Map();
for (const name of await readdir(resolve(here, "site"))) {
  const type = types[extname(name)];
  if (type) assets.set("/" + name, { type, bytes: await readFile(resolve(here, "site", name)) });
}
const server = createServer((request, response) => {
  const file = assets.get(request.url === "/" ? "/index.html" : request.url);
  if (!file) return response.writeHead(404).end();
  response.writeHead(200, { "Content-Type":file.type }).end(file.bytes);
});
await new Promise((ok, fail) => server.once("error", fail).listen(0, "127.0.0.1", ok));
let browser;
try {
  const origin = `http://127.0.0.1:${server.address().port}`;
  browser = await chromium.launch({ args: ["--disable-gpu"] });
  console.log("Chromium", browser.version());
  const page = await browser.newPage({ viewport: { width: 1380, height: 960 } });
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("request", r => {
    if (!r.url().startsWith(origin + "/") || r.method() !== "GET") errors.push(r.method()+" "+r.url());
  });
  const get = id => page.locator("#"+id).textContent();
  async function loaded(name, state = "ready") {
    await page.waitForFunction(name => document.querySelector("#name").textContent === name &&
      ["ready","error"].includes(document.body.dataset.state), name, { timeout: 65000 });
    assert.equal(await page.getAttribute("body", "data-state"), state, await get("message"));
    await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok))));
  }
  await page.goto(origin);
  await loaded("Ridgeline.fbx");
  assert.equal(await get("meshes"), "1");
  assert.equal(await get("triangles"), "1,532");
  assert.match(await get("info"), /7400 · ASCII/);
  const canvas = page.locator("canvas");
  const drawn = () => canvas.evaluate(c => {
    const { data } = c.getContext("2d").getImageData(0,0,c.width,c.height);
    let count = 0;
    for (let i=3; i<data.length; i+=4) if (data[i]>200) count++;
    return count;
  });
  // Check the actual Wasm result against the ASCII source, including winding.
  // A closed tile viewed from above should never show the base through its top.
  const geometry = await page.evaluate(async () => {
    const { makeSample } = await import("./demo.js");
    const { readScene } = await import("./load.js");
    const file = makeSample();
    const text = await file.text();
    const positions = text.match(/Vertices: [^{]+\{ a: ([^}]+)/)[1].split(",").map(Number);
    const indices = text.match(/PolygonVertexIndex: [^{]+\{ a: ([^}]+)/)[1].split(",").map(Number);
    const { points } = await readScene(file);
    const edges = new Set();
    let changed = 0;
    for (let i=0; i<indices.length; ++i) {
      const a = indices[i] < 0 ? ~indices[i] : indices[i];
      const next = indices[i%3===2 ? i-2 : i+1];
      const b = next < 0 ? ~next : next;
      edges.add(a + "/" + b);
      for (let j=0; j<3; ++j) {
        if (points[3*i+j] !== Math.fround(positions[3*a+j])) ++changed;
      }
    }
    const unmatched = [...edges].filter(e => !edges.has(e.split("/").reverse().join("/")));
    return { coordinates: points.length, changed, edges: edges.size, unmatched: unmatched.length };
  });
  assert.deepEqual(geometry, {coordinates: 1532*9, changed: 0, edges: 1532*3, unmatched: 0});
  console.log("Sample geometry",geometry);
  const basePixels = () => canvas.evaluate(c => {
    const { data } = c.getContext("2d").getImageData(0,0,c.width,c.height);
    let count = 0;
    // The sample's bottom fan has normal (0,-1,0) and a unique flat color.
    for (let i=0; i<data.length; i+=4) {
      if (data[i]===31 && data[i+1]===47 && data[i+2]===57 && data[i+3]===255) ++count;
    }
    return count;
  });
  assert.equal(await basePixels(), 0, "base visible from above");
  const original = await drawn();
  assert(original > 10000);
  if (values.screenshot) await page.screenshot({path: values.screenshot, fullPage:true});
  await canvas.press("ArrowRight");
  await page.waitForFunction(() => new Promise(ok => requestAnimationFrame(() => ok(true))));
  assert.notEqual(await drawn(), original);
  assert.equal(await basePixels(), 0, "rotation exposed the underside");
  await canvas.press("ArrowDown");
  await canvas.press("ArrowDown");
  await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => ok(true))));
  assert.equal(await basePixels(), 0, "base visible at shallow angle");
  for (let i=0; i<10; i++) await canvas.press("ArrowDown");
  await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => ok(true))));
  assert(await basePixels() > 10000, "underside missing when viewed from below");
  await page.click("#wire");
  assert.equal(await page.getAttribute("#wire","aria-pressed"), "true");
  await page.click("#reset");
  await page.setViewportSize({width:375, height:812});
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const select = file => page.locator("#file").setInputFiles(file);
  await select({name:"empty.fbx", mimeType:"application/octet-stream", buffer:Buffer.alloc(0)});
  await loaded("empty.fbx", "error");
  assert.match(await get("message"), /empty/);
  await select({name:"unsupported.fbx", mimeType:"application/octet-stream", buffer:Buffer.from("unsupported file")});
  await loaded("unsupported.fbx", "error");
  assert(await get("message"));
  await page.click("#sample");
  await loaded("Ridgeline.fbx");
  const fixtures = ["allocation-rich.fbx", "allocation-rich-binary.fbx"]
    .map(name => resolve(here, "../../tests/fixtures", name));
  for (const file of fixtures) {
    await select(file);
    await loaded(basename(file));
    assert.match(await get("info"), file === fixtures[0] ? /ASCII/ : /Binary/);
    for (const id of ["meshes","triangles","materials","stacks","clusters"]) {
      assert.equal(await get(id), "1", id);
    }
    assert(Number(await get("poseNodes")) >= 4);
  }
  // This input is independent of the UI. File paths and contents never go
  // through the HTTP server. The first call is an unmeasured warmup.
  await page.evaluate(() => {
    const input = document.createElement("input");
    input.type = "file";
    input.id = "bench";
    input.hidden = true;
    document.body.append(input);
  });
  for (const file of [null, ...fixtures, ...positionals]) {
    if (file) await page.locator("#bench").setInputFiles(resolve(file));
    const metrics = await page.evaluate(async ({ repeats, demo }) => {
      const { readScene } = await import("./load.js");
      const source = demo ? (await import("./demo.js")).makeSample() : document.querySelector("#bench").files[0];
      const results = [];
      for (let i=0; i<=repeats; i++) {
        const { result } = await readScene(source);
        if (i) results.push(result);
      }
      return results;
    }, { repeats, demo: !file });
    const label = file ? basename(file) : "Ridgeline.fbx";
    const samples = metrics.map(m => m.elapsed).sort((a,b) => a-b);
    const median = (samples[Math.floor((repeats-1)/2)]+samples[Math.floor(repeats/2)])/2;
    const { elapsed, ...counts } = metrics[0];
    for (const { elapsed: ms, ...m } of metrics) {
      assert(Number.isFinite(ms) && ms >= 0);
      assert(m.initial > 0 && m.loaded >= m.initial && m.displayed >= m.loaded);
      assert.equal(m.loaded % 65536, 0);
      assert(m.sample <= 20000 && m.sample <= m.triangles);
      assert(!m.poseError && !m.previewError, label + ": " + JSON.stringify(m));
      assert.deepEqual(m, counts);
    }
    console.log("metric " + JSON.stringify({file:label, median, samples, ...counts}));
  }
  assert.deepEqual(errors, []);
  console.log("PASS browser imports, pose evaluation, preview controls, mobile width and error recovery");
} finally {
  await browser?.close();
  server.close();
}
