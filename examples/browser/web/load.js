// readScene is a one-shot import. openInspector retains one worker per file
// for pose or selection requests until close() or cancellation.
export function readScene(file, signal) {
  return open(file, signal, false);
}
export function openInspector(file, signal) {
  return open(file, signal, true);
}

async function open(file, signal, live) {
  if (file.size > 64 * 1024 * 1024) throw new Error("Choose a file up to 64 MiB.");
  if (!file.size) throw new Error("The file is empty.");
  signal?.throwIfAborted();
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
  let current, timer, closed = false;
  function close(reason = new Error("Scene closed.")) {
    closed = true;
    worker.terminate();
    clearTimeout(timer);
    signal?.removeEventListener("abort", abort);
    current?.reject(reason);
    current = null;
  }
  const abort = () => close(signal.reason);
  signal?.addEventListener("abort", abort, { once: true });
  worker.onmessage = ({ data }) => {
    if (data.error) return close(new Error(data.error));
    clearTimeout(timer);
    current?.resolve(data);
    current = null;
  };
  worker.onerror = event => close(new Error(event.message || "Worker failed to load."));
  worker.onmessageerror = () => close(new Error("Could not read the worker response."));
  function request(data) {
    return new Promise((resolve, reject) => {
      if (closed || current) throw new Error(closed ? "Scene closed." : "Worker is busy.");
      current = {resolve,reject};
      timer = setTimeout(() => close(new Error("Operation exceeded 60 seconds.")), 60_000);
      try { worker.postMessage(data); }
      catch (error) { close(error); }
    });
  }
  const response = await request({file,live});
  if (!live) {
    close();
    return response;
  }
  return { ...response, inspect:options => request({...options,op:"inspect"}), close };
}
