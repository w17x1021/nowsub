const pagePattern = /^https:\/\/skins\.nowsub\.invalid\/[a-f0-9]{64}\/web\/(?:[\w.-]+\/)*[\w.-]+\.html$/;

export function mountWebSkin(container) {
  let url;
  let iframe;
  let loaded = false;
  let current;

  function deliver() {
    iframe.contentWindow?.postMessage({ type: 'nowsub:caption', version: 1, ...current }, '*');
  }

  return (page, caption) => {
    current = caption;
    const next = typeof page === 'string' && pagePattern.test(page) ? page : undefined;
    if (next === url) {
      if (loaded) deliver();
      return loaded;
    }
    url = next;
    loaded = false;
    iframe?.remove();
    delete container.dataset.webSkin;
    iframe = undefined;
    if (!url) return false;

    const frame = document.createElement('iframe');
    iframe = frame;
    frame.className = 'web-skin';
    frame.setAttribute('sandbox', 'allow-scripts');
    frame.setAttribute('aria-hidden', 'true');
    frame.tabIndex = -1;
    frame.referrerPolicy = 'no-referrer';
    frame.src = url;
    frame.addEventListener('load', () => {
      if (frame !== iframe) return;
      loaded = true;
      container.dataset.webSkin = '';
      deliver();
    });
    container.prepend(frame);
    return false;
  };
}
