// 翻译页扩展：下载队列 + CPU/显卡加速
// 由 index.html 以 <script type="module" src="/nowsub-extras.mjs"> 加载。

const ROUTES = [
  { id: 'zh-ja', label: '中文 → 日语' },
  { id: 'ja-zh', label: '日语 → 中文' },
  { id: 'zh-en', label: '中文 → 英语' },
  { id: 'en-zh', label: '英语 → 中文' },
  { id: 'yue-zh', label: '粤语 → 中文' },
];

function q(id) {
  return document.getElementById(id);
}

function render(modules) {
  const list = q('dl-list');
  if (!list) return;
  const empty = q('dl-empty');
  const summary = q('dl-summary');
  const byId = new Map((modules || []).map(m => [m.id, m]));
  let active = 0;
  let done = 0;
  let rendered = 0;
  list.querySelectorAll('[data-dl]').forEach(n => n.remove());

  for (const route of ROUTES) {
    const m = byId.get(route.id);
    if (!m) continue;
    rendered++;
    const running = Boolean(m.operation);
    if (running) active++;
    if (m.installed) done++;
    const pct = running ? (m.progress || 0) : (m.installed ? 100 : 0);
    const stateText = running
      ? (m.operation === 'install' ? `下载中 ${pct}%` : '处理中')
      : (m.installed ? '已下载' : '未下载');
    const color = running ? '#2f8cbb' : (m.installed ? '#22c55e' : 'var(--text-dim)');
    const action = running
      ? `<button data-act="uninstallTranslation" data-dir="${route.id}" style="padding:4px 10px;border:1px solid var(--border);border-radius:6px;background:var(--bg);cursor:pointer;font-size:11px">取消</button>`
      : m.installed
        ? `<button data-act="uninstallTranslation" data-dir="${route.id}" style="padding:4px 10px;border:1px solid var(--border);border-radius:6px;background:var(--bg);cursor:pointer;font-size:11px">删除</button>`
        : `<button data-act="installTranslation" data-dir="${route.id}" style="padding:4px 10px;border:none;border-radius:6px;background:#7cc7ec;color:#fff;cursor:pointer;font-size:11px">下载</button>`;

    const row = document.createElement('div');
    row.setAttribute('data-dl', route.id);
    row.style.cssText = 'padding:10px 12px;border:1px solid var(--border);border-radius:8px';
    row.innerHTML = `
      <div style="display:flex;align-items:center;gap:8px">
        <div style="flex:1">
          <div style="font-weight:500;font-size:13px">${route.label}</div>
          <div style="font-size:12px;color:var(--text-dim)">${m.installed ? '模型已就绪' : '下载后即可启用'}</div>
        </div>
        <span style="font-size:12px;color:${color}">${stateText}</span>
        ${action}
      </div>
      <div style="margin-top:6px;height:6px;background:var(--border);border-radius:3px;overflow:hidden">
        <div style="height:100%;width:${pct}%;background:${m.installed ? '#22c55e' : '#7cc7ec'};border-radius:3px;transition:width .3s"></div>
      </div>`;
    list.appendChild(row);
  }

  if (empty) {
    empty.style.display = rendered ? 'none' : 'block';
    if (!rendered) empty.textContent = '还没有下载任务';
  }
  if (summary) summary.textContent = active ? `${active} 个下载中` : (done ? `${done}/${ROUTES.length} 已就绪` : '空闲');

  list.querySelectorAll('[data-act]').forEach(btn => {
    btn.addEventListener('click', () => {
      const fn = window.nowsub?.[btn.getAttribute('data-act')];
      if (typeof fn === 'function') fn(btn.getAttribute('data-dir'));
    });
  });
}

function accelNote(mode, gpuReady) {
  const el = q('accel-note');
  if (gpuReady === undefined) gpuReady = Boolean(lastCudaInfo?.translateGpu);
  if (!el) return;
  const current = mode === 'gpu' ? (gpuReady ? 'GPU（显存）' : 'CPU（未找到 GPU 引擎，已回退）') : 'CPU';
  el.textContent = (mode === 'gpu'
    ? '显卡模式：翻译模型会加载到显存，需要 GPU 版引擎。'
    : 'CPU 模式：不占用显存，兼容性最好。') + ` 当前翻译：${current}`;
}

function bindAccel() {
  document.querySelectorAll('input[name="translate-accel"]').forEach(input => {
    input.addEventListener('change', () => {
      if (!input.checked) return;
      accelNote(input.value);
      const fn = window.nowsub?.setTranslateAccel;
      if (typeof fn === 'function') fn(input.value);
    });
  });
}

function syncAccel(mode) {
  if (!mode) return;
  document.querySelectorAll('input[name="translate-accel"]').forEach(input => {
    input.checked = input.value === mode;
  });
  accelNote(mode);
}

async function initialLoad() {
  const fn = window.nowsub?.getTranslationModules;
  if (typeof fn === 'function') {
    try {
      render(await fn());
    } catch {}
  }
}

let mounted = false;
function mount() {
  if (mounted || !q('dl-list')) return;
  mounted = true;
  bindAccel();
  syncAccel('cpu');
  void initialLoad();
  setTimeout(() => void initialLoad(), 1500);
  mountCuda();
  mountAsr();
  bindAsrAccel();
  mountOcr();
  bindLayout();
  syncLayout('live');
  void refreshCuda();

  const subscribe = window.nowsub?.subscribe;
  if (typeof subscribe === 'function') {
    subscribe(msg => {
      try {
        if (msg?.type === 'translationModules') render(msg.data);
        if (msg?.type === 'translateAccel') syncAccel(msg.data?.mode ?? msg.data);
        if (msg?.type === 'asrAccel') syncAsrAccel(msg.data?.mode ?? msg.data);
        if (msg?.type === 'layoutPreset') syncLayout(msg.data?.mode ?? msg.data);
      } catch {}
    });
  }
}

const observer = new MutationObserver(() => mount());
observer.observe(document.documentElement, { childList: true, subtree: true });
mount();
setInterval(mount, 1000);


// ---- GPU 加速包（CUDA）----
let lastCudaInfo = null;
function renderCuda(info) {
  if (info) lastCudaInfo = info;
  const state = q('cuda-pack-state');
  const bar = q('cuda-pack-progress');
  const note = q('cuda-pack-note');
  const button = document.querySelector('[data-cuda="install"]');
  if (!state) return;
  const fill = bar?.firstElementChild;

  const providerText = info?.provider === 'cuda' ? 'GPU（CUDA）' : 'CPU';
  if (info?.installed) {
    state.textContent = `已安装 · 当前 ${providerText}`;
    state.style.color = '#22c55e';
    if (button) {
      button.textContent = '已安装';
      button.disabled = true;
      button.style.background = 'var(--border)';
      button.style.color = 'var(--text-dim)';
      button.style.cursor = 'default';
    }
    if (bar) bar.style.display = 'none';
    if (note) note.textContent = `当前语音识别：${providerText}。如需回到 CPU，删除程序目录下的 .cuda-pack 标记即可。`;
    return;
  }

  if (info?.busy) {
    const pct = info.progress ?? 0;
    state.textContent = `下载中 ${pct}%`;
    state.style.color = '#2f8cbb';
    if (bar) bar.style.display = 'block';
    if (fill) fill.style.width = `${pct}%`;
    if (note) note.textContent = '正在下载并安装 GPU 加速包，请不要关闭程序…';
    if (button) button.disabled = true;
    return;
  }

  state.textContent = '未安装';
  state.style.color = 'var(--text-dim)';
  if (bar) bar.style.display = 'none';
  if (button) {
    button.disabled = false;
    button.textContent = '下载安装';
    button.style.background = '#7cc7ec';
    button.style.color = '#fff';
    button.style.cursor = 'pointer';
  }
  if (note) {
    note.textContent = info?.error
      ? `安装失败：${info.error}`
      : `当前语音识别：${providerText}。不改也能用；装好后识别走显卡，更快。`;
    note.style.color = info?.error ? '#ef4444' : 'var(--text-dim)';
  }
}

async function refreshCuda() {
  const fn = window.nowsub?.cudaPackStatus;
  if (typeof fn !== 'function') return null;
  try {
    const info = await fn();
    renderCuda(info);
    return info;
  } catch {
    return null;
  }
}

function mountCuda() {
  const button = document.querySelector('[data-cuda="install"]');
  if (!button || button.dataset.bound) return;
  button.dataset.bound = '1';
  void refreshCuda();
  button.addEventListener('click', async () => {
    const fn = window.nowsub?.installCudaPack;
    if (typeof fn !== 'function') return;
    try {
      await fn();
    } catch {}
    const timer = setInterval(async () => {
      const info = await refreshCuda();
      if (!info || !info.busy) clearInterval(timer);
    }, 800);
  });
  const subscribe = window.nowsub?.subscribe;
  if (typeof subscribe === 'function' && !window.__cudaSubscribed) {
    window.__cudaSubscribed = true;
    subscribe(msg => {
      if (msg?.type === 'cudaPack') renderCuda(msg.data);
    });
  }
}


// ---- 语音包（识别模型）多档选择 ----
function renderAsrModels(info) {
  const list = q('asr-model-list');
  const note = q('asr-model-note');
  if (!list || !info) return;
  const job = info.job;
  const selected = info.selected || 'sensevoice';
  list.innerHTML = '';
  for (const item of info.variants || []) {
    const isSelected = item.id === selected;
    const downloading = job && job[0] === item.id;
    const pct = downloading ? (job[1] || 0) : (item.installed ? 100 : 0);
    const sizeText = `${(item.size / 1024 / 1024).toFixed(0)} MB`;
    const stateText = downloading ? `下载中 ${pct}%` : (item.installed ? '已下载' : '未下载');
    const color = downloading ? '#2f8cbb' : (item.installed ? '#22c55e' : 'var(--text-dim)');
    let action = '';
    if (downloading) {
      action = '<button disabled style="padding:4px 10px;border:1px solid var(--border);border-radius:6px;background:var(--bg);color:var(--text-dim);font-size:11px">下载中</button>';
    } else if (isSelected) {
      action = '<span style="font-size:11px;color:#7cc7ec">使用中</span>';
    } else if (item.installed) {
      action = `<button data-asr-use="${item.id}" style="padding:4px 10px;border:none;border-radius:6px;background:#7cc7ec;color:#fff;cursor:pointer;font-size:11px">使用</button>`;
    } else if (item.id !== 'sensevoice') {
      action = `<button data-asr-get="${item.id}" style="padding:4px 10px;border:none;border-radius:6px;background:#7cc7ec;color:#fff;cursor:pointer;font-size:11px">下载</button>`;
    } else {
      action = '<span style="font-size:11px;color:var(--text-dim)">内置</span>';
    }
    const row = document.createElement('div');
    row.style.cssText = 'padding:10px 12px;border:1px solid var(--border);border-radius:8px';
    row.innerHTML = `
      <div style="display:flex;align-items:center;gap:8px">
        <div style="flex:1">
          <div style="font-weight:500;font-size:13px">${item.label}</div>
          <div style="font-size:12px;color:var(--text-dim)">${item.note} · ${sizeText} · 显存 ${item.vram}</div>
        </div>
        <span style="font-size:12px;color:${color}">${stateText}</span>
        ${action}
      </div>
      <div style="margin-top:6px;height:6px;background:var(--border);border-radius:3px;overflow:hidden">
        <div style="height:100%;width:${pct}%;background:${item.installed ? '#22c55e' : '#7cc7ec'};border-radius:3px;transition:width .3s"></div>
      </div>`;
    list.appendChild(row);
  }
  if (note) {
    const current = (info.variants || []).find(v => v.id === selected);
    note.textContent = job
      ? `正在下载 ${job[0]}（${job[1] || 0}%）…`
      : `当前使用：${current?.label || selected}。切换后重启程序生效。`;
  }
  list.querySelectorAll('[data-asr-use]').forEach(btn => {
    btn.addEventListener('click', async () => {
      try { await window.nowsub?.selectAsrModel?.(btn.getAttribute('data-asr-use')); } catch {}
      void refreshAsrModels();
    });
  });
  list.querySelectorAll('[data-asr-get]').forEach(btn => {
    btn.addEventListener('click', async () => {
      try { await window.nowsub?.installAsrModel?.(btn.getAttribute('data-asr-get')); } catch {}
      startAsrPolling();
    });
  });
}

let asrTimer = null;
async function refreshAsrModels() {
  const fn = window.nowsub?.asrModels;
  if (typeof fn !== 'function') return null;
  try {
    const info = await fn();
    renderAsrModels(info);
    return info;
  } catch { return null; }
}
function startAsrPolling() {
  if (asrTimer) return;
  asrTimer = setInterval(async () => {
    const info = await refreshAsrModels();
    if (!info || !info.job) { clearInterval(asrTimer); asrTimer = null; }
  }, 900);
}
function mountAsr() {
  const list = q('asr-model-list');
  if (!list || list.dataset.bound) return;
  list.dataset.bound = '1';
  void refreshAsrModels();
}


// ---- 语音识别加速（CPU / 显卡）----
function asrAccelNote(mode) {
  const el = q('asr-accel-note');
  if (!el) return;
  el.textContent = mode === 'gpu'
    ? '当前语音识别：GPU（需要已安装 CUDA 加速包）'
    : '当前语音识别：CPU';
}
function bindAsrAccel() {
  document.querySelectorAll('input[name="asr-accel"]').forEach(input => {
    input.addEventListener('change', () => {
      if (!input.checked) return;
      asrAccelNote(input.value);
      const fn = window.nowsub?.setAsrAccel;
      if (typeof fn === 'function') fn(input.value);
    });
  });
}
function syncAsrAccel(mode) {
  if (!mode) return;
  document.querySelectorAll('input[name="asr-accel"]').forEach(input => {
    input.checked = input.value === mode;
  });
  asrAccelNote(mode);
}


// ---- OCR 字幕识别 ----
let ocrTimer = null;
function renderOcr(state) {
  const running = q('ocr-running');
  const box = q('ocr-state');
  if (running) {
    running.textContent = state?.running ? '识别中' : '未启动';
    running.style.color = state?.running ? '#22c55e' : 'var(--text-dim)';
  }
  if (box && state) {
    if (state.running) {
      const hits = state.hits || 0;
      box.textContent = hits > 0
        ? state.text
        : (state.region
            ? '识别中… 还没读到文字（可尝试：重新框选更大的区域 / 语言选「自动」）'
            : '请先点「框选字幕区域」');
    } else {
      box.textContent = state.text || (state.region ? '已保存区域，点「开始识别」' : '还没有框选区域');
    }
  }
}
async function refreshOcr() {
  const fn = window.nowsub?.ocrStatus;
  if (typeof fn !== 'function') return null;
  try {
    const state = await fn();
    renderOcr(state);
    return state;
  } catch { return null; }
}
function mountOcr() {
  const buttons = document.querySelectorAll('[data-ocr]');
  if (!buttons.length || buttons[0].dataset.bound) return;
  buttons.forEach(btn => {
    btn.dataset.bound = '1';
    btn.addEventListener('click', async () => {
      const act = btn.getAttribute('data-ocr');
      const lang = q('ocr-lang')?.value || 'ja';
      try {
        if (act === 'overlay') await window.nowsub?.chatOverlay?.();
        else if (act === 'pick') await window.nowsub?.ocrPick?.(lang);
        else if (act === 'start') await window.nowsub?.ocrStart?.(lang);
        else await window.nowsub?.ocrStop?.();
      } catch {}
      if (act !== 'stop') startOcrPolling();
      setTimeout(() => void refreshOcr(), 600);
    });
  });
  void refreshOcr();
}
function startOcrPolling() {
  if (ocrTimer) return;
  ocrTimer = setInterval(async () => {
    const state = await refreshOcr();
    if (state && !state.running && ocrTimer) { /* 保持轮询，便于看框选结果 */ }
  }, 800);
}


// ---- 字幕布局预设 ----
function layoutNote(mode) {
  const el = q('layout-note');
  if (!el) return;
  const map = {
    live: '当前：直播模式 · 观众弹幕在上（大字），语音在下（小字）',
    duo: '当前：直播+游戏 · 上方弹幕（中号），下方语音（大号）',
    anime: '当前：追番模式 · 番剧台词最大，弹幕在底部一行',
  };
  el.textContent = map[mode] || '';
  const top = q('layout-top');
  const bottom = q('layout-bottom');
  if (top && bottom) {
    const anime = mode === 'anime';
    const ratio = mode === 'duo' ? 50 : anime ? 70 : 60;
    top.style.flex = `0 0 ${ratio}%`;
    top.style.order = anime ? '2' : '1';
    bottom.style.order = anime ? '1' : '2';
    top.textContent = anime ? '\u{1F4AC} 弹幕（底部一行）' : '\u{1F4AC} 观众弹幕（上方）';
    bottom.textContent = anime ? '\u{1F3AE} 番剧台词（最大字）' : '\u{1F3AE} 语音字幕（下方）';
    top.style.fontSize = anime ? '11px' : '13px';
    bottom.style.fontSize = anime ? '20px' : '18px';
    top.style.borderBottom = anime ? 'none' : '1px dashed rgba(255,255,255,.15)';
    bottom.style.borderBottom = anime ? '1px dashed rgba(255,255,255,.15)' : 'none';
  }
}
function bindLayout() {
  document.querySelectorAll('input[name="layout-preset"]').forEach(input => {
    input.addEventListener('change', () => {
      if (!input.checked) return;
      layoutNote(input.value);
      const fn = window.nowsub?.setLayoutPreset;
      if (typeof fn === 'function') fn(input.value);
    });
  });
}
function syncLayout(mode) {
  if (!mode) return;
  document.querySelectorAll('input[name="layout-preset"]').forEach(input => {
    input.checked = input.value === mode;
  });
  layoutNote(mode);
}
