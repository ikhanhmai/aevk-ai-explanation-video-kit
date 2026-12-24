// The page side of frame capture, as source text the driver evaluates in the player page.
//
// A frame is drawn on the main thread, read back, and handed to one of a few workers that POST its
// pixels to the page server: as they are, or (`png`) as a PNG of a snapshot of the canvas, which takes
// the browser and the driver several times as long as drawing the frame. Nothing is POSTed from the main
// thread (a blob POST there runs out of blob memory at 4K), and the main thread draws the next frame
// meanwhile. `capture` resolves when every listed frame has been accepted by the server, and reports
// per frame whether a triangle of the geometry reaches the frame.
export const CAPTURE_PAGE_SOURCE = `(() => {
  const workerSource = [
    'onmessage = async (e) => {',
    '  const { bmp, pixels, frame, sink } = e.data;',
    '  try {',
    // The bytes, not a blob of them: blobs are only let go by garbage collection, and sixty frames filled their store.
    '    let body = pixels;',
    '    if (bmp) {',
    '      const oc = new OffscreenCanvas(bmp.width, bmp.height);',
    '      oc.getContext("2d").drawImage(bmp, 0, 0);',
    '      bmp.close();',
    '      body = await oc.convertToBlob({ type: "image/png" });',
    '    }',
    // A network error (not an HTTP answer) is retried twice: Chrome may reuse a keep-alive socket the server is
    // just closing. The upload is idempotent, since the sink keeps the last body for each name.
    '    let r;',
    '    for (let attempt = 0; ; attempt++) {',
    '      try { r = await fetch(sink + "?name=frame-" + frame, { method: "POST", body }); break; }',
    '      catch (netErr) { if (attempt >= 2) throw netErr; }',
    '    }',
    '    if (!r.ok) throw new Error("sink answered " + r.status);',
    '    postMessage({ frame });',
    '  } catch (err) { postMessage({ frame, error: String(err && err.message || err) }); }',
    '};',
  ].join('\\n');
  let workers = [];
  const sink = location.origin + '/sink/' + new URLSearchParams(location.search).get('sink');
  let lost = false;

  function watchContext() {
    lost = false;
    const canvas = document.querySelector('canvas');
    canvas.addEventListener('webglcontextlost', () => { lost = true; });
  }

  function startWorkers(count) {
    stopWorkers();
    const url = URL.createObjectURL(new Blob([workerSource], { type: 'text/javascript' }));
    workers = Array.from({ length: count }, () => {
      const w = new Worker(url);
      const slot = { w, waiting: new Map() };
      w.onmessage = (e) => {
        const done = slot.waiting.get(e.data.frame);
        slot.waiting.delete(e.data.frame);
        if (done) done(e.data.error);
      };
      return slot;
    });
  }

  function stopWorkers() {
    for (const s of workers) s.w.terminate();
    workers = [];
  }

  // A second handle on the scene, only to ask whether any triangle reaches the frame: a frame with
  // geometry in view that comes out as one colour is a failed draw, one with nothing in view is not.
  let geometry = null;
  async function prepareVisibility(sceneText) {
    const wasm = await import('/wasm/flatshade_wasm.js');
    await wasm.default();
    if (geometry) geometry.free();
    geometry = wasm.load(sceneText);
  }

  function triangleInView(t) {
    geometry.geometry(t, 0, 0);
    const v = geometry.vertices();
    const [w, h] = [geometry.width(), geometry.height()];
    for (let i = 0; i + 17 < v.length; i += 18) {
      const xs = [v[i], v[i + 6], v[i + 12]];
      const ys = [v[i + 1], v[i + 7], v[i + 13]];
      if (Math.max(...xs) >= 0 && Math.min(...xs) <= w && Math.max(...ys) >= 0 && Math.min(...ys) <= h) return true;
    }
    return false;
  }

  // Draws the listed { t, index } frames and uploads them with up to \`depth\` uploads in flight.
  async function capture(list, depth, png) {
    const inflight = new Set();
    const visible = [];
    for (const [k, { t, index }] of list.entries()) {
      if (lost) throw new Error('webgl context lost');
      window.glPlayer.seek(t, index);
      visible.push(triangleInView(t));
      const canvas = document.querySelector('canvas');
      const frame = png ? { bmp: await createImageBitmap(canvas) }
        : { pixels: window.glPlayer.readPixels(new Uint8Array(canvas.width * canvas.height * 4)).buffer };
      const slot = workers[k % workers.length];
      const p = new Promise((resolve, reject) => {
        slot.waiting.set(index, (error) => (error ? reject(new Error(error)) : resolve()));
        slot.w.postMessage({ ...frame, frame: index, sink }, Object.values(frame));
      }).finally(() => inflight.delete(p));
      inflight.add(p);
      if (inflight.size >= depth) await Promise.race(inflight);
    }
    await Promise.all(inflight);
    if (lost) throw new Error('webgl context lost');
    return visible;
  }

  window.frameCapture = { watchContext, prepareVisibility, startWorkers, stopWorkers, capture, isLost: () => lost };
})();`;
