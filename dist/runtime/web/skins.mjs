export function mountSkins(host, call, t, named) {
  const list = document.querySelector('#skin-list');
  const importButton = document.querySelector('#import-skin');
  const menu = document.querySelector('#skin-menu');
  const source = menu.querySelector('[data-skin-command="openSkinLink"]');
  const location = menu.querySelector('[data-skin-command="openSkinLocation"]');
  const uninstall = menu.querySelector('[data-skin-command="uninstallSkin"]');
  let targetId;
  let selected;
  let cards = new Map();
  let layout;

  for (const action of [source, location, uninstall]) {
    action.addEventListener('click', () => {
      menu.hidePopover();
      void call(action.dataset.skinCommand, targetId);
    });
  }

  function openMenu(event, card, skin, isActive) {
    event.preventDefault();
    event.stopPropagation();
    targetId = skin.id;
    updateMenuName();
    source.disabled = !skin.link || typeof host.openSkinLink !== 'function';
    location.hidden = !skin.hasFile || typeof host.openSkinLocation !== 'function';
    uninstall.disabled = isActive || skin.id === 'default' || typeof host.uninstallSkin !== 'function';
    if (!menu.matches(':popover-open')) menu.showPopover();
    const anchor = card.getBoundingClientRect();
    const x = event.clientX || anchor.left + 12;
    const y = event.clientY || anchor.top + 12;
    menu.style.left = `${Math.max(4, Math.min(x, innerWidth - menu.offsetWidth - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, innerHeight - menu.offsetHeight - 4))}px`;
    menu.querySelector('button:not(:disabled):not([hidden])')?.focus();
  }

  const builtin = { id: 'default', name: '默认字幕', author: { name: 'NowSub！' }, version: '1.0.0', settings: [] };
  importButton.disabled = typeof host.importSkin !== 'function';
  importButton.addEventListener('click', () => void call('importSkin'));

  function updateMenuName() {
    const name = cards.get(targetId)?.name.textContent;
    menu.setAttribute('aria-label', name
      ? named('namedSkinActions', '{name}的操作', name) : t('skinActions', '皮肤操作'));
  }

  function updateNames() {
    for (const { cover } of cards.values()) {
      if (cover.tagName !== 'IMG') cover.textContent = t('captions', '实时字幕');
    }
    if (menu.matches(':popover-open')) updateMenuName();
  }

  function render(state = {}) {
    const skins = Array.isArray(state.items) && state.items.length ? state.items : [builtin];
    const active = skins.find(skin => skin.id === state.active) || skins[0];
    const currentLayout = JSON.stringify(skins.map(({ id, version }) => [id, version]));
    if (layout !== currentLayout || selected !== active.id) {
      if (menu.matches(':popover-open')) menu.hidePopover();
      list.replaceChildren();
      cards = new Map();
      for (const skin of skins) {
        const card = document.createElement('button');
        card.type = 'button';
        card.className = 'skin-card';
        card.toggleAttribute('data-active', skin.id === active.id);
        const cover = document.createElement(skin.cover ? 'img' : 'span');
        cover.className = 'skin-cover';
        if (skin.cover) {
          cover.src = skin.cover;
          cover.alt = '';
          cover.draggable = false;
        }
        const meta = document.createElement('span');
        meta.className = 'skin-meta';
        const isActive = skin.id === active.id;
        const name = document.createElement('strong');
        cards.set(skin.id, { name, cover });
        card.setAttribute('aria-pressed', String(isActive));
        card.setAttribute('aria-haspopup', 'true');
        card.addEventListener('click', () => {
          if (!isActive) void call('selectSkin', skin.id);
        });
        const detail = document.createElement('small');
        const author = skin.author?.name || 'NowSub！';
        detail.textContent = `${author === 'NowSub' ? 'NowSub！' : author} · v${skin.version}`;
        meta.append(name, detail);
        card.addEventListener('contextmenu', event => openMenu(event, card, skin, isActive));
        card.addEventListener('keydown', event => {
          if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
            openMenu(event, card, skin, isActive);
          }
        });
        card.append(cover, meta);
        list.append(card);
      }
      selected = active.id;
      layout = currentLayout;
    }
    for (const skin of skins) {
      cards.get(skin.id).name.textContent = skin.displayName ?? skin.name;
    }
    updateNames();
  }
  render();
  return { render, updateNames };
}
