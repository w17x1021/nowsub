/**
 * Synchronized 1-to-1 skin + stream player.
 * Each skin enters with its own matched sentence and streams partials -> bilingual hold -> next skin.
 */
export function createStreamPlayer({ skins, onEnterSkin, onFrame }) {
  let index = 0;
  let timer;

  function clearSchedule() {
    clearTimeout(timer);
    timer = undefined;
  }

  function initialFrame(skin, reduced) {
    const { partials, translation } = skin.stream;
    if (reduced) {
      return { captions: [partials[partials.length - 1], translation], placeholder: false };
    }
    return { captions: [partials[0], ' '], placeholder: true };
  }

  function playCurrent({ immediate = false } = {}) {
    clearSchedule();
    const skin = skins[index];
    const { partials, translation } = skin.stream;
    const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    const first = initialFrame(skin, reduced);

    onEnterSkin(skin, first, { immediate });

    if (reduced) {
      timer = setTimeout(() => {
        index = (index + 1) % skins.length;
        playCurrent();
      }, 3800);
      return;
    }

    let stepIndex = 1;

    function nextStep() {
      if (stepIndex < partials.length) {
        const text = partials[stepIndex];
        stepIndex++;
        onFrame({ captions: [text, ' '], placeholder: true });
        timer = setTimeout(nextStep, 420);
        return;
      }

      const finalLine = partials[partials.length - 1];
      onFrame({ captions: [finalLine, translation], placeholder: false });

      timer = setTimeout(() => {
        index = (index + 1) % skins.length;
        playCurrent();
      }, 2800);
    }

    timer = setTimeout(nextStep, 560);
  }

  return {
    start() {
      playCurrent({ immediate: true });
    },
    nextSkin() {
      index = (index + 1) % skins.length;
      playCurrent();
    },
    nextLanguage() {
      const currentPair = `${skins[index].stream.sourceLang}-${skins[index].stream.targetLang}`;
      for (let offset = 1; offset <= skins.length; offset++) {
        const candidate = (index + offset) % skins.length;
        const pair = `${skins[candidate].stream.sourceLang}-${skins[candidate].stream.targetLang}`;
        if (pair !== currentPair) {
          index = candidate;
          playCurrent();
          return;
        }
      }
      this.nextSkin();
    },
    stop() {
      clearSchedule();
    },
  };
}
