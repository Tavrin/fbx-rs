import { makeSample, makeRotor, makeSail, makeTwist } from "./demo.js";
import { openInspector } from "./load.js";
import { preview } from "./preview.js";

import { bindScene } from "./scene.js";

const byId = id => document.getElementById(id);
const show = preview(document.querySelector("canvas"), byId("wire"), byId("reset"));
const sample = makeSample();
const rotor = makeRotor();
const sail = makeSail();
const twist = makeTwist();
const urls = new Map([sample,rotor,sail,twist].map(f => [f,URL.createObjectURL(f)]));
const counts = ["meshes", "triangles", "materials", "clusters", "stacks", "poseNodes"];
const memory = n => (n/1048576).toFixed(2) + " MiB";
let pending;
function notice(message) {
  byId("message").textContent = message;
  byId("message").hidden = !message;
}
async function inspect(file) {
  pending?.abort();
  pending = new AbortController();
  const { signal } = pending;
  document.body.dataset.state = "loading";
  const example = urls.has(file) ? file : sample;
  byId("download").href = urls.get(example);
  byId("download").download = example.name;
  byId("download").textContent = "Download "+example.name+" ↓";
  for (const id of ["surface","inspector","timeline","transform"]) byId(id).hidden = true;
  byId("paint").disabled = true;
  byId("paint").ariaPressed = "false";
  notice("");
  show([]);
  byId("empty").hidden = true;
  byId("name").textContent = file.name;
  byId("info").textContent = "Reading file…";
  byId("view-label").textContent = "";
  for (const id of [...counts, "elapsed", "initial", "loaded"]) byId(id).textContent = "—";
  try {
    const session = await openInspector(file, signal);
    const r = session.result;
    if (signal.aborted) return;
    byId("info").textContent = `FBX ${r.version} · ${r.binary ? "Binary" : "ASCII"} · ${(r.bytes/1024).toLocaleString("en", {maximumFractionDigits: 1})} KiB`;
    for (const id of counts) byId(id).textContent = r[id]?.toLocaleString("en") ?? "—";
    byId("elapsed").textContent = r.elapsed.toFixed(2) + " ms";
    for (const id of ["initial", "loaded"]) byId(id).textContent = memory(r[id]);
    const warnings = [];
    if (r.warnings || r.unsupported) warnings.push(r.warnings+" import warnings · "+r.unsupported+" unsupported features");
    if (r.poseError) warnings.push(r.poseError);
    bindScene(session,signal,show,notice,warnings);
  } catch (error) {
    if (signal.aborted) return;
    pending.abort();
    notice(error.message);
    byId("info").textContent = "Import failed";
    document.body.dataset.state = "error";
  }
}
byId("open").onclick = () => byId("file").click();
byId("twist").onclick = () => inspect(twist);
byId("sail").onclick = () => inspect(sail);
byId("motion").onclick = () => inspect(rotor);
byId("sample").onclick = () => inspect(sample);
byId("file").onchange = e => {
  const file = e.target.files[0];
  e.target.value = "";
  if (file) inspect(file);
};
window.ondragover = e => { e.preventDefault(); document.body.classList.add("drag"); };
window.ondragleave = () => document.body.classList.remove("drag");
window.ondrop = e => {
  e.preventDefault();
  document.body.classList.remove("drag");
  if (e.dataTransfer.files[0]) inspect(e.dataTransfer.files[0]);
};
inspect(sample);

// The hosted site includes a ZIP. The extracted copy has no nested ZIP.
if (location.hostname === "tavrin.github.io" && !location.pathname.endsWith("FBX-Inspector.html")) document.getElementById("archive").hidden = false;
