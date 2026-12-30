import init, { import_fbx } from "./fbx_browser.js";

// Each request gets a fresh worker and memory. No previous large file can
// change the starting size, and a failed import cannot retain a scene.
self.onmessage = async ({ data: file }) => {
  try {
    const { memory } = await init();
    const bytes = new Uint8Array(await file.arrayBuffer());
    const initial = memory.buffer.byteLength;
    const start = performance.now();
    const scene = import_fbx(bytes);
    const elapsed = performance.now() - start;
    const loaded = memory.buffer.byteLength;
    try {
      const result = {
        version: scene.version, meshes: scene.meshes, triangles: scene.triangles,
        materials: scene.materials, stacks: scene.stacks, clusters: scene.clusters,
        warnings: scene.warnings, unsupported: scene.unsupported, initial, loaded, elapsed,
        bytes: bytes.byteLength, binary: scene.binary,
      };
      // Evaluation and preview are separate operations. Report partial
      // success when the importer can load more than the example can show.
      try { result.poseNodes = scene.pose_nodes(); }
      catch (error) { result.poseError = String(error); }
      let points = new Float32Array();
      try { points = scene.preview(); }
      catch (error) { result.previewError = String(error); }
      result.displayed = memory.buffer.byteLength;
      result.sample = points.length / 9;
      self.postMessage({ result, points }, [points.buffer]);
    } finally {
      scene.free();
    }
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};
