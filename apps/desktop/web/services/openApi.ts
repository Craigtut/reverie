import type { DocumentTarget } from '../terminal/interaction/documentTarget';
import { invoke } from './runtime';

// Open an external URL via the desktop opener (real Tauri) or the browser
// fixture (new tab). The Rust `open_url` command allowlists http/https.
export function openExternalUrl(url: string): Promise<void> {
  return invoke('open_url', { url });
}

export function resolveTerminalDocument(sessionId: string, target: DocumentTarget) {
  return invoke<string[]>('resolve_terminal_document', { sessionId, target });
}

export function openTerminalDocument(path: string) {
  return invoke<void>('open_terminal_document', { path });
}
