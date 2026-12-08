const fallbackDelay = 400;

export function connectCaptionFeed(edo, required, receive, connectLocal) {
  if (edo?.version !== 1 || typeof edo.subscribe !== 'function') {
    if (!required) connectLocal(receive);
    return;
  }

  let usingEdo = false;
  let stopLocal;
  const startLocal = () => {
    if (!usingEdo && !required) {
      stopLocal = connectLocal(message => {
        if (!usingEdo) receive(message);
      });
    }
  };
  const fallback = required ? undefined : setTimeout(startLocal, fallbackDelay);

  function onMessages(messages) {
    if (!Array.isArray(messages)) return;
    if (!usingEdo) {
      usingEdo = true;
      clearTimeout(fallback);
      if (stopLocal) {
        stopLocal();
        receive({ type: 'caption', data: { text: '' } });
        receive({ type: 'style' }, true);
      }
    }
    for (const message of messages) {
      if (message?.type === 'caption' || message?.type === 'style') receive(message, true);
    }
  }

  try {
    edo.subscribe('captions', onMessages);
  } catch {
    clearTimeout(fallback);
    startLocal();
  }
}
