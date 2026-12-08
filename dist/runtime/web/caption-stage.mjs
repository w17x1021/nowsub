import { createRenderer } from './renderer.mjs';

const TRANSITION_MS = 620;
const EASING = 'cubic-bezier(0.22, 1, 0.36, 1)';

/**
 * Borderless GPU-composited transition presets.
 * Each slot owns its own (skin, frame) snapshot so outgoing skin never flashes incoming copy.
 */
const TRANSITIONS = Object.freeze({
  prism: {
    duration: TRANSITION_MS,
    incoming: [
      { clipPath: 'polygon(-16% 0%, 0% 0%, -14% 100%, -16% 100%)' },
      { clipPath: 'polygon(-16% 0%, 114% 0%, 100% 100%, -16% 100%)' },
    ],
    outgoing: [
      { clipPath: 'polygon(0% 0%, 116% 0%, 116% 100%, -14% 100%)' },
      { clipPath: 'polygon(114% 0%, 116% 0%, 116% 100%, 100% 100%)' },
    ],
  },
  scan: {
    duration: 560,
    incoming: [
      { clipPath: 'inset(0% 0% 100% 0%)' },
      { clipPath: 'inset(0% 0% 0% 0%)' },
    ],
    outgoing: [
      { clipPath: 'inset(0% 0% 0% 0%)' },
      { clipPath: 'inset(100% 0% 0% 0%)' },
    ],
  },
  curtain: {
    duration: TRANSITION_MS,
    incoming: [
      { clipPath: 'inset(4% 50% 4% 50% round 18px)', transform: 'scale(0.97)', opacity: 0.35 },
      { clipPath: 'inset(0% 0% 0% 0% round 0px)', transform: 'scale(1)', opacity: 1 },
    ],
    outgoing: [
      { opacity: 1, transform: 'scale(1)', filter: 'blur(0px)' },
      { opacity: 0, transform: 'scale(1.02)', filter: 'blur(5px)' },
    ],
  },
  portal: {
    duration: TRANSITION_MS,
    incoming: [
      { clipPath: 'circle(0% at 50% 65%)', transform: 'scale(0.975)' },
      { clipPath: 'circle(85% at 50% 65%)', transform: 'scale(1)' },
    ],
    outgoing: [
      { opacity: 1, transform: 'scale(1)', filter: 'blur(0px)' },
      { opacity: 0, transform: 'scale(0.98)', filter: 'blur(5px)' },
    ],
  },
});

const imageCache = new Map();

export function preloadSkins(skins, fontSpecs = []) {
  for (const skin of skins) {
    const url = skin.style.backgroundImage;
    if (!url || imageCache.has(url)) continue;
    const img = new Image();
    const ready = new Promise(resolve => {
      img.onload = () => {
        if (typeof img.decode === 'function') {
          img.decode().then(() => resolve(true), () => resolve(true));
        } else {
          resolve(true);
        }
      };
      img.onerror = () => resolve(false);
    });
    img.src = url;
    imageCache.set(url, ready);
  }
  if (document.fonts && fontSpecs.length) {
    return Promise.allSettled(fontSpecs.map(spec => document.fonts.load(spec)));
  }
  return Promise.resolve();
}

function createSlot(slotEl) {
  const raster = slotEl.querySelector('[data-raster]');
  const composite = slotEl.querySelector('[data-composite]');
  const draw = createRenderer(slotEl, raster, composite);
  return {
    el: slotEl,
    draw,
    skin: null,
    frame: { captions: [], placeholder: false },
  };
}

export function createCaptionStage(stageRoot, initialSkin, initialFrame) {
  const viewport = stageRoot.querySelector('[data-stage-viewport]');
  const slotEls = stageRoot.querySelectorAll('[data-stage-slot]');
  const slots = [createSlot(slotEls[0]), createSlot(slotEls[1])];

  let activeIndex = 0;
  let runningAnimations = [];
  let transitionSerial = 0;

  slots[0].skin = initialSkin;
  slots[0].frame = initialFrame;
  slots[0].el.hidden = false;
  slots[1].el.hidden = true;
  stageRoot.dataset.skin = initialSkin.id;

  function clearAnimations() {
    for (const anim of runningAnimations) anim.cancel();
    runningAnimations = [];
  }

  function renderSlot(slot) {
    if (!slot.skin || slot.el.hidden) return;
    slot.draw(slot.frame.captions, slot.skin.style, slot.frame.placeholder);
  }

  function renderVisible() {
    for (const slot of slots) renderSlot(slot);
  }

  function setFrame(captions, placeholder = false) {
    const active = slots[activeIndex];
    active.frame = { captions, placeholder };
    renderSlot(active);
  }

  async function enterSkin(nextSkin, firstFrame, { immediate = false } = {}) {
    const serial = ++transitionSerial;
    clearAnimations();

    const outgoing = slots[activeIndex];
    const nextIndex = 1 - activeIndex;
    const incoming = slots[nextIndex];
    activeIndex = nextIndex;
    incoming.skin = nextSkin;
    incoming.frame = firstFrame;
    stageRoot.dataset.skin = nextSkin.id;

    const bgUrl = nextSkin.style.backgroundImage;
    if (bgUrl && imageCache.has(bgUrl)) {
      await Promise.race([
        imageCache.get(bgUrl),
        new Promise(resolve => setTimeout(resolve, 80)),
      ]);
      if (serial !== transitionSerial) return;
    }

    const reducedMotion =
      immediate ||
      typeof incoming.el.animate !== 'function' ||
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

    incoming.el.hidden = false;
    renderSlot(incoming);

    if (reducedMotion || !outgoing.skin) {
      outgoing.el.hidden = true;
      return;
    }

    outgoing.el.hidden = false;
    renderSlot(outgoing);

    const preset = TRANSITIONS[nextSkin.transition] ?? TRANSITIONS.prism;
    const timing = { duration: preset.duration, easing: EASING, fill: 'both' };

    const animIn = incoming.el.animate(preset.incoming, timing);
    const animOut = outgoing.el.animate(preset.outgoing, timing);
    runningAnimations = [animIn, animOut];

    await Promise.allSettled(runningAnimations.map(anim => anim.finished));
    if (serial !== transitionSerial) return;

    outgoing.el.hidden = true;
    clearAnimations();
  }

  const observer = new ResizeObserver(() => renderVisible());
  observer.observe(viewport);
  window.addEventListener('resize', renderVisible);
  renderVisible();

  return {
    refresh: renderVisible,
    setFrame,
    enterSkin,
    destroy() {
      clearAnimations();
      observer.disconnect();
      window.removeEventListener('resize', renderVisible);
    },
  };
}
