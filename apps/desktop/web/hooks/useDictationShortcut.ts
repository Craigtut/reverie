import { useEffect, useEffectEvent } from 'react';

import { DICTATION_KEY as key, usesCommandKey } from '../domain/shortcuts';
import { useDevice } from '../services/device';
import { usePaletteStore } from '../store/paletteStore';

function sessionOwnsKeyboard(event: KeyboardEvent) {
  if (document.hidden || usePaletteStore.getState().paletteOpen) return false;
  if (document.querySelector('dialog[open], [aria-modal="true"], [role="menu"]')) return false;
  const target = event.target;
  if (!(target instanceof HTMLElement)) return true;
  // The terminal also uses a textarea, including for hardware keyboards.
  if (target.closest('[data-testid="terminal-viewport"]')) return true;
  return !target.isContentEditable && !target.closest('input, textarea, select, [role="textbox"]');
}

// Capture before the terminal encodes Ctrl+M as Enter. Consume repeats and
// the matching release too, including when the modifiers are released first.
export function useDictationShortcut(toggle: () => void) {
  const { platform } = useDevice();
  const command = usesCommandKey(platform);
  const activate = useEffectEvent(toggle);

  useEffect(() => {
    let pressed = false;
    function handle(event: KeyboardEvent) {
      if (event.key.toUpperCase() !== key && event.code !== `Key${key}`) return;
      if (event.type === 'keyup') {
        if (!pressed) return;
        pressed = false;
      } else if (!pressed || !event.repeat) {
        if (
          event.defaultPrevented ||
          event.isComposing ||
          !event.shiftKey ||
          event.altKey ||
          event.metaKey !== command ||
          event.ctrlKey === command ||
          !sessionOwnsKeyboard(event)
        )
          return;
        pressed = true;
      }
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.type === 'keydown' && !event.repeat) activate();
    }
    const reset = () => {
      pressed = false;
    };
    window.addEventListener('keydown', handle, true);
    window.addEventListener('keyup', handle, true);
    window.addEventListener('blur', reset);
    return () => {
      window.removeEventListener('keydown', handle, true);
      window.removeEventListener('keyup', handle, true);
      window.removeEventListener('blur', reset);
    };
  }, [command]);

  return `${command ? 'Meta' : 'Control'}+Shift+${key}`;
}
