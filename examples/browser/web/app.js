import { makeSample } from "./demo.js";
import { readScene } from "./load.js";
import { preview } from "./preview.js";

const byId = id => document.getElementById(id);
const show = preview(document.querySelector("canvas"), byId("wire"), byId("reset"));
const sample = makeSample();
byId("download").href = URL.createObjectURL(sample);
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
  notice("");
  show([]);
  byId("empty").hidden = true;
  byId("name").textContent = file.name;
  byId("info").textContent = "Reading file…";
  byId("view-label").textContent = "";
  for (const id of [...counts, "elapsed", "initial", "loaded"]) byId(id).textContent = "—";
  try {
    const { result: r, points } = await readScene(file, signal);
    if (signal.aborted) return;
    byId("info").textContent = `FBX ${r.version} · ${r.binary ? "Binary" : "ASCII"} · ${(r.bytes/1024).toLocaleString("en", {maximumFractionDigits: 1})} KiB`;
    for (const id of counts) byId(id).textContent = r[id]?.toLocaleString("en") ?? "—";
    byId("elapsed").textContent = r.elapsed.toFixed(2) + " ms";
    for (const id of ["initial", "loaded"]) byId(id).textContent = memory(r[id]);
    byId("empty").hidden = r.sample > 0;
    byId("view-label").textContent = r.sample ? r.sample.toLocaleString("en") + " preview triangles" : "";
    const messages = [r.poseError, r.previewError];
    if (r.warnings || r.unsupported) messages.push(`Import warnings: ${r.warnings}. Unsupported features: ${r.unsupported}.`);
    notice(messages.filter(Boolean).join(" "));
    show(points);
    document.body.dataset.state = "ready";
  } catch (error) {
    if (signal.aborted) return;
    notice(error.message);
    byId("info").textContent = "Import failed";
    document.body.dataset.state = "error";
  }
}
byId("open").onclick = () => byId("file").click();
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
