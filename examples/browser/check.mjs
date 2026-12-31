// Real browser smoke test and measurement harness. Run after bash build.sh.
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { basename, extname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
const { chromium } = createRequire(import.meta.url)("playwright");
const { values, positionals } = parseArgs({
  options: { offline: { type: "boolean" }, screenshot: { type: "string" }, repeats: { type: "string", default: "5" } },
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
  const offline = pathToFileURL(resolve(here,"site/FBX-Inspector.html")).href;
  if (values.offline) {
    await page.context().setOffline(true);
    page.setDefaultTimeout(7500);
  }
  const errors = [];
  page.on("console", message => {
    if (message.type() === "error") console.error(message.text().slice(0,240));
  });
  page.on("pageerror", e => errors.push(e.message));
  page.on("request", r => {
    const local = values.offline
      ? r.url() === offline || r.url().startsWith("blob:")
      : r.url().startsWith(origin + "/");
    if (!local || r.method() !== "GET") errors.push(r.method()+" "+r.url().slice(0,200));
  });
  const get = id => page.locator("#"+id).textContent();
  async function loaded(name, state = "ready") {
    await page.waitForFunction(name => document.querySelector("#name").textContent === name &&
      ["ready","error"].includes(document.body.dataset.state), name, { timeout: 65000 });
    assert.equal(await page.getAttribute("body", "data-state"), state, await get("message"));
    await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok))));
  }
  await page.goto(values.offline ? offline : origin);
  assert.deepEqual(errors,[]);
  await loaded("Ridgeline.fbx");
  if (values.offline) {
    assert(await page.locator("#archive").isHidden());
    const [download] = await Promise.all([page.waitForEvent("download"),page.click("#licenses")]);
    assert.deepEqual(await readFile(await download.path()),await readFile(resolve(here,"site/notices.txt")));
    console.log("PASS single-file offline load and license download");
  }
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
    await page.evaluate(()=>document.querySelector("#file").addEventListener("change",e=>{window.testSkin=e.target.files[0];},{once:true,capture:true}));
    await select(file);
    await loaded(basename(file));
    assert.match(await get("info"), file === fixtures[0] ? /ASCII/ : /Binary/);
    for (const id of ["meshes","triangles","materials","stacks","clusters"]) {
      assert.equal(await get(id), "1", id);
    }
    assert(Number(await get("poseNodes")) >= 4);
    assert.match(await get("slots"), /Mat/);
    assert.equal(await get("mode"), "Linear skin + Blend shapes");
    assert.match(await get("motion-note"), /world-space/);
    await scrub(0);
    // The animation belongs to Tri. The scale helper that carries the
    // mesh inherits the translation through its world transform.
    assert.equal(await get("world"),"0  0  0");
    await scrub(1000);
    assert.equal(await get("world"),"10  0  0");
    // Control point 1 has no weights. It must follow the animated
    // instance exactly once, even when the mesh has a skin.
    const delta = await page.evaluate(async () => {
      const {openInspector}=await import("./load.js");
      const live=await openInspector(window.testSkin);
      try {
        const node=live.catalog.nodes.find(n=>n.mesh===0).id;
        const frame=t=>live.inspect({geometry:false, mesh:0,node,clip:0,time:t});
        const a=await frame(0),b=await frame(1);
        return b.deformed[3]-a.deformed[3];
      } finally { live.close(); }
    });
    assert(Math.abs(delta-10)<1e-5);
    await page.selectOption("#node","1");
    await sampled();
    assert.match(await get("selection"),/Tri/);
    await scrub(1000);
    assert.equal(await get("translation"),"10  0  0");
    await page.fill("#search","bone");
    const bone = await page.locator("#node option").first().getAttribute("value");
    assert(bone);
    await page.selectOption("#node",bone);
    await sampled();
    assert.match(await get("selection"), /Bone/);
    assert.equal(await drawn(),0);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }
  async function sampled() {
    await page.waitForFunction(() => document.querySelector("#viewport").getAttribute("aria-busy")==="false");
    assert.equal(await page.getAttribute("body","data-state"),"ready",await get("message"));
    await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok))));
  }
  async function scrub(value) {
    await page.locator("#time").evaluate((s,v) => { s.value=v; s.dispatchEvent(new Event("input")); },value);
    await sampled();
  }
  await page.setViewportSize({width:1380,height:960});
  await page.click("#twist");
  await loaded("Twist.fbx");
  assert.equal(await get("meshes"),"3");
  await scrub(500);
  for (const [i,mode] of ["Dual quaternion skin","Linear skin","Blended skin"].entries()) {
    await page.selectOption("#mesh",String(i));
    await sampled();
    assert.equal(await get("mode"),mode);
    assert(await drawn()>0);
    if (values.screenshot) await page.locator("#viewport").screenshot({path:values.screenshot+".method"+i+".png"});
    if (values.screenshot && i===0) await page.screenshot({path:values.screenshot+".twist.png",fullPage:true});
  }
  const radius=await page.evaluate(async () => {
    const {openInspector}=await import("./load.js");
    const {makeTwist}=await import("./demo.js");
    const live=await openInspector(makeTwist());
    try {
      const radii=[];
      for(let mesh=0;mesh<3;mesh++){
        const node=live.catalog.nodes.find(n=>n.mesh===mesh).id;
        for(const time of [0,1,2]) {
          const {deformed:p}=await live.inspect({node,mesh,clip:0,time,geometry:false});
          const ring=[];
          for(let j=0;j<p.length;j+=3) if(Math.abs(p[j])<1e-8) ring.push(Math.hypot(p[j+1],p[j+2]));
          radii.push([Math.min(...ring),Math.max(...ring)]);
        }
      }
      return radii;
    }finally{live.close()}
  });
  const cosine=Math.cos(80*Math.PI/180);
  for(const [i,pair] of radius.entries()){
    const expect = i===4 ? cosine : i===7 ? (1+cosine)*.5 : 1;
    assert(pair.every(v=>Math.abs(v-expect)<1e-6),JSON.stringify(radius));
  }
  console.log("PASS animated twist, all three midpoint radii",radius);
  await page.setViewportSize({width:375,height:812});
  await page.click("#sail");
  await loaded("Sail.fbx");
  assert.equal(await get("mode"),"Linear skin + Blend shapes");
  assert.equal(await get("clusters"),"2");
  assert.equal(await get("triangles"),"768");
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await page.setViewportSize({width:1380,height:960});
  await scrub(500);
  if (values.screenshot) await page.screenshot({path: values.screenshot+".sail.png",fullPage:true});
  const sail = await page.evaluate(async () => {
    const {openInspector}=await import("./load.js");
    const {makeSail}=await import("./demo.js");
    const file=makeSail();
    const live=await openInspector(file);
    const node=live.catalog.nodes.find(n=>n.mesh===0).id;
    const at=time=>live.inspect({node,mesh:0,clip:0,time,geometry:false});
    const a=await at(0),b=await at(1),c=await at(2);
    live.close();
    const middle=Array.from(a.deformed).findIndex((x,i)=>i%3===0 && x===0 && Math.abs(a.deformed[i+1]-.125)<1e-5);
    const anchor=Array.from(a.deformed).findIndex((x,i)=>i%3===0 && x===-3);
    const tip=Array.from(a.deformed).findIndex((x,i)=>i%3===0 && x===3);
    const dq=await openInspector(new Blob([(await file.text()).replace('"Linear"', '"DualQuaternion"')]));
    const dual=await dq.inspect({node,mesh:0,clip:0,time:1,geometry:true});
    dq.close();
    const noBone=await openInspector(new Blob([(await file.text()).replace(' C: "OO",4,7','')]));
    const unsupported=await noBone.inspect({node,mesh:0,clip:0,time:1,geometry:true});
    noBone.close();
    return {start:a.deformed.length, same:a.deformed.every((v,i)=>c.deformed[i]===v),
      anchor:b.deformed[anchor+1]-a.deformed[anchor+1],precise:b.deformed instanceof Float64Array, tip:b.deformed[tip+1]-a.deformed[tip+1],
      middle:b.deformed[middle+1]-a.deformed[middle+1], z:b.deformed[middle+2],
      dual:dual.deformed.every((v,i)=>Math.abs(v-b.deformed[i])<1e-8),fallback:unsupported.points.length,error:unsupported.deformError};
  });
  assert.equal(sail.start,768*9);
  assert(sail.same);
  assert(sail.precise);
  assert.equal(sail.anchor,0);
  assert(Math.abs(sail.tip-1)<1e-5,JSON.stringify(sail));
  assert(Math.abs(sail.middle-.33)<1e-5,JSON.stringify(sail));
  assert(Math.abs(sail.z-1.65)<1e-5,JSON.stringify(sail));
  assert.equal(sail.fallback,768*9);
  assert(sail.dual);
  assert.match(sail.error,/missing bone/);
  console.log("PASS animated skin and morph, in-place loop, DQ translation and missing bone fallback",sail);
  await page.click("#motion");
  await loaded("Turbine.fbx");
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.equal(await get("meshes"),"2");
  assert.equal(await get("stacks"),"2");
  assert.equal(await get("mode"),"Rigid motion");
  assert.match(await get("selection"),/Rotor/);
  assert.match(await get("slots"), /Ceramic/);
  assert.match(await get("slots"), /Enamel/);
  assert.match(await get("slots"), /Rim/);
  assert.equal(await page.locator("#slots button").count(),3);
  assert.equal(await get("world"),"0  4  0");
  assert.match(await get("slots"),/4 faces · 12 tris/);
  assert.match(await get("slots"),/2 faces · 6 tris/);
  assert.match(await get("slots"),/15 faces · 30 tris/);
  await page.setViewportSize({width:1380,height:960});
  await scrub(0);
  const hash = () => canvas.evaluate(c => {
    const {data} = c.getContext("2d").getImageData(0,0,c.width,c.height);
    let sum = 0;
    for (let i=0; i<data.length; ++i) sum = (Math.imul(sum,31)+data[i])>>>0;
    return sum;
  });
  const start = await hash();
  await scrub(250);
  const forward = await get("rotation");
  assert.equal(forward,"0  0  0.707  0.707");
  assert.notEqual(await hash(),start,"rigid geometry did not move");
  if (values.screenshot) await page.screenshot({path: values.screenshot+".motion.png",fullPage:true});
  const color = await hash();
  await page.click('#slots button[data-slot="1"]');
  await sampled();
  assert.notEqual(await hash(),color,"highlight did not change assignment colors");
  assert.equal(await page.getAttribute('#slots button[data-slot="1"]',"aria-pressed"),"true");
  await page.click("#paint");
  assert.equal(await page.getAttribute("#paint","aria-pressed"),"false");
  await page.selectOption("#clip","1");
  await scrub(250);
  assert.notEqual(await get("rotation"),forward);
  const prior = await get("seconds");
  await page.click("#play");
  await page.waitForFunction(prior => document.querySelector("#seconds").textContent!==prior,prior);
  await page.click("#play");
  assert.equal(await get("play"),"Play");
  await page.selectOption("#mesh","1");
  await sampled();
  assert.match(await get("selection"),/Mast/);
  assert.equal(await page.locator("#slots button").count(),1);
  assert.match(await get("topology"), /12 tris/);
  await page.selectOption("#mesh","0");
  await sampled();
  await page.click("#play");
  await page.click("#sample");
  await loaded("Ridgeline.fbx");
  assert(await page.locator("#timeline").isHidden());
  assert.equal(await get("play"),"Play");
  assert.equal(await basePixels(),0);
  // A second instance references the same geometry with another slot
  // ordering. Verify all sampled triangles and cancellation of a live request.
  const instance = await page.evaluate(async () => {
    const { makeRotor } = await import("./demo.js");
    const { openInspector } = await import("./load.js");
    const original = await makeRotor().text();
    const text = original.replace("Objects: {", 'Objects: {\n Model: 41, "Model::Twin", "Mesh" { }')
      .replace("Connections: {", "Connections: {\n C: \"OO\",1,41\n C: \"OO\",41,10\n C: \"OO\",4,41\n C: \"OO\",3,41\n C: \"OO\",5,41");
    const controller = new AbortController();
    const live = await openInspector(new Blob([text]),controller.signal);
    const select = name => ({geometry:true, mesh:0, node:live.catalog.nodes.find(n=>n.name===name).id,
      clip:0, time:.5});
    const a = await live.inspect(select("Rotor"));
    const b = await live.inspect(select("Twin"));
    const pending = live.inspect(select("Rotor"));
    controller.abort();
    const aborted = await pending.then(()=>false,e=>e.name==="AbortError");
    return { names:[a,b].map(item=>item.geometry.slots[0].name),
      assignment:[0,1,2].map(slot=>a.slots.filter(v=>v===slot).length), aborted };
  });
  assert.match(instance.names[0],/Ceramic/);
  assert.match(instance.names[1],/Enamel/);
  assert.deepEqual(instance.assignment,[12,6,30]);
  assert(instance.aborted);
  console.log("PASS hierarchy, skinned pose, material slots, animated rigid geometry and scene replacement");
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
