// Pass a File or Blob. A rejected import leaves the page ready for the next file.
export function readScene(file, signal) {
  return new Promise((resolve, reject) => {
    if (file.size > 64 * 1024 * 1024) throw new Error("Choose a file up to 64 MiB.");
    if (!file.size) throw new Error("The file is empty.");
    signal?.throwIfAborted();
    const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    const abort = () => finish(reject, signal.reason);
    const timer = setTimeout(() => finish(reject, new Error("Import exceeded 60 seconds.")), 60_000);
    function finish(callback, value) {
      worker.terminate();
      clearTimeout(timer);
      signal?.removeEventListener("abort", abort);
      callback(value);
    }
    signal?.addEventListener("abort", abort, { once: true });
    worker.onmessage = ({ data }) => data.error
      ? finish(reject, new Error(data.error))
      : finish(resolve, data);
    worker.onerror = event => finish(reject, new Error(event.message || "Worker failed to load."));
    worker.onmessageerror = () => finish(reject, new Error("Could not read the worker response."));
    try { worker.postMessage(file); }
    catch (error) { finish(reject, error); }
  });
}
