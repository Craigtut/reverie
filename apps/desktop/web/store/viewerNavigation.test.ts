import { beforeEach, describe, expect, it, vi } from 'vitest';
import { viewerBack } from '../hooks/useViewerBack';
import { useNavigationStore as nav } from './navigationStore';
import { useViewerNavigation as viewer } from './viewerNavigation';
import { useOverlayStore as overlay } from './overlayStore';

vi.mock('../services/runtime', () => ({ appRuntimeMode: () => 'browser-fixture' }));

describe('viewer back navigation', () => {
  beforeEach(() => {
    viewer.setState(viewer.getInitialState());
    nav.setState(nav.getInitialState());
    overlay.setState(overlay.getInitialState());
  });

  it('dismisses a confirmation, composer, session, topic and project before returning through tabs', () => {
    const { setTab, push } = viewer.getState();
    setTab('recent');
    setTab('projects');
    push({ kind: 'project', deviceId: 'a', projectId: 'p' });
    push({ kind: 'topic', deviceId: 'a', topicId: 't' });
    const session = { deviceId: 'a', topicId: 't', sessionId: 's' };
    nav.getState().openRemote({ deviceId: 'a', topicId: 't', backTo: session });
    const onConfirm = vi.fn();
    overlay.getState().requestConfirm({ title: 'Remove?', confirmLabel: 'Remove', onConfirm });
    viewerBack();
    expect(onConfirm).not.toHaveBeenCalled();
    expect(overlay.getState().confirm).toBeNull();
    expect(nav.getState().remoteSelection).toHaveProperty('backTo');
    viewerBack();
    expect(nav.getState().remoteSelection).toBe(session);
    viewerBack();
    expect(nav.getState().remoteSelection).toBeNull();
    expect(viewer.getState().browse.at(-1)?.kind).toBe('topic');
    viewerBack();
    expect(viewer.getState().browse.at(-1)?.kind).toBe('project');
    viewerBack();
    expect(viewer.getState().browse).toEqual([]);
    viewerBack();
    expect(viewer.getState().tab).toBe('recent');
    viewerBack();
    expect(viewer.getState().tab).toBe('home');
  });

  it('preserves project depth when switching tabs and bounds history on revisits', () => {
    const { setTab, push } = viewer.getState();
    setTab('projects');
    push({ kind: 'project', deviceId: 'a', projectId: 'p' });
    setTab('recent');
    setTab('projects');
    setTab('settings');
    viewerBack();
    expect(viewer.getState().tab).toBe('projects');
    expect(viewer.getState().browse).toHaveLength(1);
    setTab('projects');
    expect(viewer.getState().browse).toEqual([]);
    expect(viewer.getState().history).toEqual(['home', 'recent']);
    setTab('home');
    expect(viewer.getState().history).toEqual([]);
  });
});
