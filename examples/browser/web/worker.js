import init, { import_fbx } from "./fbx_browser.js";

// One input per worker. Only the interactive page retains the parsed scene.
let scene;
function catalog() {
  const hierarchy = scene.hierarchy(), times = scene.clip_times();
  const nodes = [], clips = [];
  for (let i=0; i<hierarchy.length; i+=3) {
    nodes.push({ id:i/3, name:scene.node_name(i/3), parent:hierarchy[i],
      mesh:hierarchy[i+1], kind:hierarchy[i+2] });
  }
  for (let i=0; i<times.length; i+=2) {
    clips.push({ name:scene.clip_name(i/2), begin:times[i], end:times[i+1] });
  }
  const meshes = Array.from({length:Math.min(scene.meshes,5000)}, (_, id) =>
    ({id, name:scene.mesh_name(id), triangles:scene.mesh_size(id)}));
  return { nodes, clips, meshes, count:scene.nodes };
}

function inspect({mesh, node, clip, time, geometry}) {
  const data = {};
  const transfer = [];
  if (geometry && mesh >= 0) {
    const [vertices, polygons, parts, uv, skin, blend] = scene.mesh_details(mesh);
    const assignments = scene.assignments(mesh,node), slots = [];
    for (let i=0; i<assignments.length; i+=4) {
      const material = assignments[i+1];
      slots.push({slot:assignments[i], material, name:material<0 ? "Unassigned" : scene.material_label(material),
        faces:assignments[i+2], triangles:assignments[i+3]});
    }
    data.geometry = {vertices, polygons, parts, uv, skin, blend, slots, skinMethod:scene.skin_method(mesh),
      name:scene.mesh_name(mesh), triangles:scene.mesh_size(mesh)};
    try {
      data.points = scene.mesh_points(mesh);
      data.slots = scene.mesh_slots(mesh);
      transfer.push(data.points.buffer, data.slots.buffer);
    } catch (error) { data.previewError = String(error); }
  }
  if (node !== undefined) {
    let frame;
    try {
      frame = scene.frame(node,clip,time,mesh>=0 ? mesh : undefined);
      data.pose = frame.take_pose();
      try {
        data.deformed = frame.take_points();
        if (data.deformed) transfer.push(data.deformed.buffer);
      } catch (error) { data.deformError = String(error); }
    } catch (error) { data.poseError = String(error); }
    finally { frame?.free(); }
  }
  self.postMessage(data, transfer);
}

self.onmessage = async ({ data }) => {
  try {
    if (data.op === "inspect") return inspect(data);
    const { memory } = await init();
    const bytes = new Uint8Array(await data.file.arrayBuffer());
    const initial = memory.buffer.byteLength;
    const start = performance.now();
    scene = import_fbx(bytes);
    const elapsed = performance.now() - start;
    const loaded = memory.buffer.byteLength;
    const result = {
      version: scene.version, meshes: scene.meshes, triangles: scene.triangles,
      materials: scene.materials, stacks: scene.stacks, clusters: scene.clusters,
      warnings: scene.warnings, unsupported: scene.unsupported, initial, loaded, elapsed,
      bytes: bytes.byteLength, binary: scene.binary,
    };
    try { result.poseNodes = scene.pose_nodes(); }
    catch (error) { result.poseError = String(error); }
    if (data.live) {
      self.postMessage({ result, catalog:catalog() });
      return;
    }
    // Preserve the one-shot readScene summary and local coordinates.
    let points = new Float32Array();
    try { points = scene.preview(); }
    catch (error) { result.previewError = String(error); }
    result.displayed = memory.buffer.byteLength;
    result.sample = points.length / 9;
    self.postMessage({ result, points }, [points.buffer]);
    scene.free();
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};
