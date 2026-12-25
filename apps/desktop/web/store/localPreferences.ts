// Device-local UI preferences survive app restarts without changing a paired workspace.
export function readBool(key: string, fallback: boolean): boolean {
  try {
    const raw = window.localStorage.getItem(key);
    return raw === null ? fallback : raw === 'true';
  } catch {
    return fallback;
  }
}

export function writeBool(key: string, value: boolean) {
  try {
    window.localStorage.setItem(key, value ? 'true' : 'false');
  } catch {
    // Private mode or a denied store: the preference just won't persist.
  }
}
