import { palette } from "./preview.js";

const el = id => document.getElementById(id);
const text = (id, value) => { el(id).textContent = value; };
const count = n => n.toLocaleString("en");
const vector = values => Array.from(values,v => Number(v.toFixed(3))).join("  ");
const kind = ["Group","Mesh","Bone","Camera","Light"];

// Iterative traversal preserves hierarchy on deeply nested scenes.
function ordered(nodes) {
  const roots = [], children = nodes.map(() => []);
  for (const n of nodes) (children[n.parent] ?? roots).push(n);
  const stack = roots.reverse().map(n => [n,0]), rows = [];
  while (stack.length) {
    const [n,d] = stack.pop();
    const prefix = "\u00a0".repeat(Math.min(12,d)*2)+(d ? "└ " : "");
    rows.push({ id:n.id, label:prefix+(n.name || (n.id ? "Node "+n.id : "Scene root"))+" · "+kind[n.kind] });
    for (const child of children[n.id].reverse()) stack.push([child,d+1]);
  }
  return rows;
}

export function bindScene(session, signal, show, notice, warnings) {
  const {nodes, clips, meshes, count:total} = session.catalog;
  const rows = ordered(nodes);
  const largest = meshes.reduce((a,b) => !a || a.triangles<=b.triangles ? b : a, null);
  let mesh = largest?.id ?? -1, node = nodes.find(n => n.mesh===mesh)?.id;
  if (mesh<0 && nodes.length) node = nodes[1]?.id ?? 0;
  let clip = clips.length ? 0 : undefined;
  const identity = new Float64Array([1,0,0,0,1,0,0,0,1,0,0,0]);
  let deformed;
  let selected, pose, focus = -1, paint = false, refit = true;
  let busy = false, revision = 0, player = null;
  const search = el("search"), hierarchy = el("node"), picker = el("mesh");
  const slider = el("time"), play = el("play");
  search.value = "";
  el("inspector").hidden = false;
  text("node-total", count(total)+" nodes");
  if (total>nodes.length || meshes.length<session.result.meshes || clips.length<session.result.stacks) {
    warnings.push("Showing the first "+count(nodes.length)+" nodes, "+count(meshes.length)+" meshes and "+count(clips.length)+" clips.");
  }

  function list() {
    const term = search.value.trim().toLowerCase();
    const options = document.createDocumentFragment();
    for (const row of rows) {
      if (!term || row.label.toLowerCase().includes(term)) options.append(new Option(row.label,row.id));
    }
    hierarchy.replaceChildren(options);
    hierarchy.value = String(node);
    if (!hierarchy.length) hierarchy.add(new Option("No matching nodes","",true,true));
  }
  search.oninput = list;
  list();
  picker.replaceChildren(new Option("No attached mesh",-1));
  picker.options[0].disabled = true;
  for (const m of meshes) picker.add(new Option((m.name || "Mesh "+m.id)+" · "+count(m.triangles)+" tris",m.id));
  picker.disabled = !meshes.length;
  el("clip").replaceChildren(...clips.map((c,i) => new Option(c.name || "Clip "+(i+1),i)));
  slider.value = 500;
  const placeholder = new Float32Array();

  function recolor() {
    el("paint").ariaPressed = String(paint);
    for (const button of el("slots").children) button.ariaPressed = String(paint && Number(button.dataset.slot)===focus);
    show(deformed ?? selected?.points ?? placeholder, { paint, focus, slots:selected?.slots, refit,
      matrix:deformed ? identity : pose && selected?.rigid && clips.length ? pose.subarray(13) : null });
    refit = false;
  }
  el("paint").onclick = () => { paint = !paint; focus = -1; recolor(); };

  function details(result) {
    selected = result;
    const g = result.geometry;
    const assigned = g?.slots.some(s => s.material >= 0);
    el("surface").hidden = !g;
    el("empty").hidden = Boolean(result.points?.length);
    text("empty", mesh<0 ? "This node has no mesh" : "No triangles to display");
    text("view-label", result.points?.length ? count(result.points.length/9)+" preview triangles" : "");
    text("selection", node===undefined ? "Geometry without a listed node" :
      (nodes[node].name || "Node "+node)+" · "+kind[nodes[node].kind]+" · #"+node);
    el("slots").replaceChildren();
    el("paint").disabled = !assigned;
    paint = Boolean(assigned);
    focus = -1;
    selected.rigid = g && !g.skin && !g.blend && node!==undefined;
    if (!g) return;
    text("surface-name", g.name || "Mesh "+mesh);
    text("topology", count(g.vertices)+" vertices · "+count(g.polygons)+" faces · "+count(g.triangles)+" tris · "+count(g.uv)+" UV sets");
    text("slot-guide", !assigned ? "No assigned material." :
      (g.parts>g.slots.length ? "First "+g.slots.length+" of "+count(g.parts)+" slots. " : "")+
      "Select a slot to highlight its triangles. Counts include the entire mesh.");
    if (!assigned) return;
    for (const slot of g.slots) {
      const button = document.createElement("button"), name = document.createElement("span");
      const swatch = document.createElement("i"), usage = document.createElement("small");
      button.dataset.slot = slot.slot;
      swatch.style.backgroundColor = "rgb("+palette[slot.slot%palette.length].join(",")+")";
      name.textContent = slot.slot+" · "+slot.name;
      usage.textContent = count(slot.faces)+" faces · "+count(slot.triangles)+" tris";
      button.append(swatch,name,usage);
      button.onclick = () => {
        paint = true;
        focus = focus===slot.slot ? -1 : slot.slot;
        recolor();
      };
      el("slots").append(button);
    }
  }

  function pause() {
    player = null;
    text("play","Play");
    play.ariaPressed = "false";
  }
  function apply(result,time) {
    if (result.geometry || mesh<0) details(result);
    if (Boolean(deformed)!==Boolean(result.deformed)) refit = true;
    deformed = result.deformed;
    pose = result.pose;
    el("transform").hidden = !pose;
    if (pose) {
      text("translation",vector(pose.subarray(0,3)));
      text("rotation",vector(pose.subarray(3,7)));
      text("scale",vector(pose.subarray(7,10)));
      text("world",vector(pose.subarray(10,13)));
    }
    const c = clips[clip];
    el("timeline").hidden = !c || node===undefined;
    if (c) {
      text("seconds",time.toFixed(3)+" / "+c.end.toFixed(3)+" s");
      const g = selected?.geometry;
      const mode = deformed ? [g.skin && (g.skinMethod ? g.skinMethod+" skin" : "Skin"),g.blend && "Blend shapes"].filter(Boolean).join(" + ") :
        !pose ? "Pose unavailable" : selected?.rigid ? "Rigid motion" : "Node pose only";
      text("mode",mode);
      text("motion-note", deformed ? "Live world-space vertices. Reset view to center the current frame." :
        g && !selected.rigid ? "Showing the original mesh in local space. Only the node pose updates." :
        selected?.rigid ? "Evaluated geometry transform. Reset view to center the current frame." : "Read the evaluated transform under Node pose.");
      play.disabled = slider.disabled = !(c.end > c.begin && pose);
    }
    if (result.poseError) pause();
    notice([...warnings, selected?.previewError, result.poseError, result.deformError && result.deformError+" · Showing original mesh."].filter(Boolean).join(" "));
    recolor();
    document.body.dataset.state = "ready";
    el("viewport").setAttribute("aria-busy","false");
  }

  // At most one evaluation is in flight. If a slider or selection changes,
  // skip old results and process only the latest request.
  async function update() {
    const ticket = ++revision;
    if (busy || signal.aborted) return;
    busy = true;
    const c = clips[clip], t = Number(slider.value)/1000;
    const time = c ? (1-t)*c.begin+t*c.end : 0;
    el("viewport").setAttribute("aria-busy","true");
    try {
      const response = await session.inspect({ mesh, node, clip, time, geometry:!selected });
      if (!signal.aborted && ticket===revision) apply(response,time);
    } catch (error) {
      if (!signal.aborted) {
        pause();
        notice(error.message);
        document.body.dataset.state = "error";
        el("viewport").setAttribute("aria-busy","false");
        session.close();
      }
    } finally {
      busy = false;
      if (ticket!==revision && !signal.aborted && document.body.dataset.state!=="error") update();
    }
  }
  function select() {
    pause();
    slider.value = 500;
    selected = null;
    deformed = null;
    refit = true;
    picker.value = String(mesh);
    el("surface").hidden = el("transform").hidden = el("timeline").hidden = true;
    el("paint").disabled = true;
    show(placeholder);
    update();
  }
  hierarchy.onchange = () => {
    if (!hierarchy.value) return;
    node = Number(hierarchy.value);
    mesh = nodes[node].mesh;
    select();
  };
  picker.onchange = () => {
    mesh = Number(picker.value);
    node = nodes.find(n => n.mesh===mesh)?.id;
    search.value = "";
    list();
    select();
  };
  el("clip").onchange = () => {
    pause();
    clip = Number(el("clip").value);
    refit = true;
    slider.value = 0;
    update();
  };
  slider.oninput = () => { pause(); update(); };
  play.onclick = () => {
    if (player) return pause();
    const c = clips[clip], duration = 1000*(c.end-c.begin);
    const started = performance.now()-duration*Number(slider.value)/1000;
    text("play","Pause");
    play.ariaPressed = "true";
    const tick = now => {
      if (player!==tick || signal.aborted) return;
      if (!busy && now>=started) {
        slider.value = ((now-started)%duration)/duration*1000;
        update();
      }
      requestAnimationFrame(tick);
    };
    player = tick;
    requestAnimationFrame(tick);
  };
  signal.addEventListener("abort", pause, {once:true});
  select();
}
