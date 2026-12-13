import { documentAt, type DocumentHit } from './documentTarget';
import type { TerminalController } from '../terminalController';
import type { BufferCell, MenuModel } from './types';

interface Options {
  controller: Pick<TerminalController, 'getDocumentSessionId' | 'getDocumentRow' | 'getSurface'>;
  session: () => { id: string; agentKind: string } | null;
  resolve: (hit: DocumentHit) => Promise<string[]>;
  open: (path: string) => Promise<void>;
  preview: (text: string | null) => void;
  menu: (model: MenuModel) => void;
  notice: (message: string) => void;
}

export function sameDocument(a: DocumentHit | null, b: DocumentHit | null) {
  return (
    a === b ||
    Boolean(
      a &&
        b &&
        a.sessionId === b.sessionId &&
        a.row === b.row &&
        a.startCol === b.startCol &&
        a.endCol === b.endCol &&
        a.href === b.href &&
        a.target.kind === b.target.kind,
    )
  );
}

// Only local terminals receive this capability. Hover and click have separate
// lifetimes so releasing Shift after a click cannot cancel the requested open.
export function createDocumentGestures(options: Options) {
  const { controller, session, resolve, open, menu, notice, preview } = options;
  let hovered: DocumentHit | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let request = 0;
  function current(id: string) {
    return id === controller.getDocumentSessionId() && id === session()?.id;
  }
  function hit(cell: BufferCell) {
    const selected = session();
    if (!selected || selected.id !== controller.getDocumentSessionId()) return null;
    return documentAt(
      cell,
      controller.getSurface().cols,
      controller.getDocumentRow,
      selected.id,
      selected.agentKind === 'codex_cli',
    );
  }
  function hover(next: DocumentHit | null) {
    if (sameDocument(next, hovered)) return;
    hovered = next;
    clearTimeout(timer);
    preview(null);
    if (!next) return;
    timer = setTimeout(async () => {
      const paths = await resolve(next).catch(() => []);
      if (hovered !== next || !current(next.sessionId)) return;
      if (paths.length) preview(paths.length === 1 ? paths[0] : `${paths.length} matching files`);
    }, 100);
  }
  async function activate(doc: DocumentHit, event: Pick<PointerEvent, 'clientX' | 'clientY'>) {
    const id = ++request;
    const valid = () => id === request && current(doc.sessionId);
    function choose(path: string) {
      if (valid())
        void open(path).catch(() => notice('Couldn’t open this file in its default app.'));
    }
    try {
      const paths = await resolve(doc);
      if (!valid()) return;
      if (!paths.length) {
        notice('No supported local file found for this link.');
        return;
      }
      if (paths.length === 1) {
        choose(paths[0]);
        return;
      }
      menu({
        open: true,
        x: event.clientX,
        y: event.clientY,
        items: paths.map(path => ({
          id: path,
          label: path,
          group: 'open',
          enabled: true,
          onInvoke: () => choose(path),
        })),
      });
    } catch {
      if (valid()) notice('Couldn’t look up this document.');
    }
  }
  return {
    hit,
    hover,
    activate,
    reset() {
      request++;
      hover(null);
    },
  };
}

export type DocumentGestures = ReturnType<typeof createDocumentGestures>;
