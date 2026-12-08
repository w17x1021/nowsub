const params = new URLSearchParams(location.search);
if (params.has('api') || params.has('port')) {
  location.replace('/s/' + location.search);
} else {
  hydrateDownload();
  mountDialogs();
  if (document.querySelector('[data-stage]')) {
    void mountHomepage();
  }
}

function hydrateDownload() {
  const links = document.querySelectorAll('[data-download]');
  const versionEls = document.querySelectorAll('[data-version]');
  if (!links.length) return;
  fetch('/version.json', { cache: 'no-cache' })
    .then(response => (response.ok ? response.json() : null))
    .then(release => {
      if (!/^\d+\.\d+\.\d+$/.test(release?.version) || !release?.installer?.url) return;
      const url = new URL(release.installer.url);
      if (url.protocol !== 'https:' || !url.pathname.endsWith(`/NowSub-v${release.version}-setup.exe`)) return;
      for (const download of links) {
        download.href = url.href;
        download.hidden = false;
      }
      for (const ver of versionEls) {
        ver.textContent = `v${release.version}`;
        ver.hidden = false;
      }
    })
    .catch(() => {});
}

function mountDialogs() {
  for (const trigger of document.querySelectorAll('[data-open-dialog]')) {
    trigger.addEventListener('click', () => {
      const dialog = document.getElementById(trigger.dataset.openDialog);
      dialog?.showModal();
    });
  }
  for (const dialog of document.querySelectorAll('dialog.home-dialog')) {
    dialog.querySelector('[data-close-dialog]')?.addEventListener('click', () => dialog.close());
    dialog.addEventListener('click', event => {
      if (event.target === dialog) dialog.close();
    });
  }
}

async function mountHomepage() {
  const [{ PRELOAD_FONTS, SKINS }, { createCaptionStage, preloadSkins }, { createStreamPlayer }] =
    await Promise.all([
      import('./home-data.mjs'),
      import('./caption-stage.mjs'),
      import('./stream-player.mjs'),
    ]);

  await preloadSkins(SKINS, PRELOAD_FONTS);

  const stageEl = document.querySelector('[data-stage]');
  const viewportEl = stageEl.querySelector('[data-stage-viewport]');
  const skinNameEl = stageEl.querySelector('[data-skin-name]');
  const sourceLangEl = stageEl.querySelector('[data-source-lang]');
  const targetLangEl = stageEl.querySelector('[data-target-lang]');
  const nextSkinBtn = stageEl.querySelector('[data-next-skin]');
  const cycleLangBtn = stageEl.querySelector('[data-cycle-lang]');

  const firstSkin = SKINS[0];
  const stage = createCaptionStage(stageEl, firstSkin, {
    captions: [firstSkin.stream.partials[0], ' '],
    placeholder: true,
  });

  const player = createStreamPlayer({
    skins: SKINS,
    onEnterSkin(skin, firstFrame, options) {
      document.body.dataset.skin = skin.id;
      skinNameEl.textContent = skin.name;
      sourceLangEl.textContent = skin.stream.sourceLang;
      targetLangEl.textContent = skin.stream.targetLang;
      void stage.enterSkin(skin, firstFrame, options);
    },
    onFrame(frame) {
      stage.setFrame(frame.captions, frame.placeholder);
    },
  });

  viewportEl.addEventListener('click', () => player.nextSkin());
  nextSkinBtn.addEventListener('click', () => player.nextSkin());
  cycleLangBtn.addEventListener('click', () => player.nextLanguage());

  player.start();
}

// 接收桌面端推送的观众弹幕（走 WebView2 消息通道，不打断字幕连接）
if (window.chrome?.webview) {
  window.chrome.webview.addEventListener('message', event => {
    const data = event?.data;
    if (!data) return;
    if (data.type === 'layout') {
      window.__nowsubLayoutPreset = data.mode || 'live';
      if (typeof window.__nowsubLayoutChanged === 'function') window.__nowsubLayoutChanged();
      return;
    }
    if (data.type !== 'chat') return;
    const lines = Array.isArray(data.lines) ? data.lines : [];
    if (typeof window.__nowsubSetChat === 'function') window.__nowsubSetChat(lines);
  });
}
