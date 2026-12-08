export function mountSpout(raster) {
  const bridge = window.chrome.webview;
  const output = document.createElement('canvas');
  const context = output.getContext('2d', { willReadFrequently: true });
  let shared;
  let id;
  let dirty = false;
  let inFlight = false;
  let timer;

  function schedule() {
    if (shared && dirty && !inFlight && timer === undefined) timer = setTimeout(publish, 32);
  }

  function publish() {
    timer = undefined;
    if (!shared) return;
    // A new buffer can arrive before the page has redrawn at its new viewport size.
    if (raster.width !== output.width || raster.height !== output.height) return;
    context.clearRect(0, 0, output.width, output.height);
    context.globalAlpha = Number(getComputedStyle(raster).opacity);
    context.drawImage(raster, 0, 0, output.width, output.height);
    shared.set(context.getImageData(0, 0, output.width, output.height).data);
    dirty = raster.getAnimations().some(animation => animation.playState === 'running');
    inFlight = true;
    bridge.postMessage(`NowSub.SpoutFrame:${id}`);
  }

  bridge.addEventListener('sharedbufferreceived', event => {
    const buffer = event.getBuffer();
    const { id: frameId, width, height } = event.additionalData;
    if (buffer.byteLength !== width * height * 4) {
      bridge.releaseBuffer(buffer);
      return;
    }
    if (shared) bridge.releaseBuffer(shared.buffer);
    id = frameId;
    output.width = width;
    output.height = height;
    shared = new Uint8Array(buffer);
    inFlight = false;
    dirty = true;
    schedule();
  });
  bridge.addEventListener('message', ({ data }) => {
    if (data?.kind !== 'spoutFrameAccepted' || data.id !== id) return;
    inFlight = false;
    schedule();
  });
  window.addEventListener('pagehide', () => {
    clearTimeout(timer);
    if (shared) bridge.releaseBuffer(shared.buffer);
    shared = undefined;
  });
  bridge.postMessage('NowSub.SpoutReady');

  return () => {
    dirty = true;
    schedule();
  };
}
