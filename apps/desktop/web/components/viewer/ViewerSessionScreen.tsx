import { viewerBack } from '../../hooks/useViewerBack';
import { useState } from 'react';

import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import type { RemoteRoute } from '../../store/peerNavigation';
import { peerAgentKind, remoteCell } from '../../store/peerNavigation';
import { AgentGlyph } from '../glyphs';
import { Typography } from '../primitives/Typography';
import { PeerWorkspaceStage } from '../session/PeerWorkspaceStage';
import { GlassBackButton } from './chrome';

// A remote session, or a new topic or session form, filling a phone's screen.
// The stage is the desktop's PeerWorkspaceStage unchanged. The header is the
// phone's: a glass back button and the session's name and place, no tab strip.
export function ViewerSessionScreen({ selection }: { selection: RemoteRoute }) {
  const [toolbar, setToolbar] = useState<HTMLElement | null>(null);
  const tree = useDeviceTrees().find(t => t.device.id === selection.deviceId);
  const topic = selection.topicId ? tree?.topics.get(selection.topicId) : undefined;
  const session = topic?.sessions.find(s => s.id === selection.sessionId);
  const saved = tree?.device.preview?.sessions.find(
    s => s.topicId === selection.topicId && s.id === selection.sessionId,
  );
  const project = selection.newTopicProjectId
    ? tree?.projects.find(p => p.id === selection.newTopicProjectId)
    : null;
  const title =
    session?.title ??
    saved?.title ??
    (selection.sessionId ? 'Session' : selection.newTopicProjectId ? 'New topic' : 'New session');
  const place = [tree?.device.name, project?.name ?? topic?.label.replace(' / ', ' · ')]
    .filter(Boolean)
    .join(' · ');
  return (
    <section className={screenClass} aria-label={title}>
      <header className={headerClass}>
        <GlassBackButton label="Back" onBack={viewerBack} />
        <div className={titleClass}>
          <div className={nameClass}>
            {session ? (
              <AgentGlyph kind={peerAgentKind(session.agent)} state={remoteCell(session)} />
            ) : saved ? (
              <AgentGlyph kind={peerAgentKind(saved.agent)} state="unknown" />
            ) : null}
            <Typography variant="bodyAlt" truncate>
              {title}
            </Typography>
          </div>
          <Typography variant="caption" tone="muted" truncate>
            {place}
          </Typography>
        </div>
        <div ref={setToolbar} className={toolbarClass} />
      </header>
      <div className={stageClass}>
        <PeerWorkspaceStage
          selection={selection}
          toolbar={toolbar}
          key={JSON.stringify([
            selection.deviceId,
            selection.topicId,
            selection.sessionId,
            selection.terminalId,
          ])}
        />
      </div>
    </section>
  );
}

const screenClass = css({
  height: '100%',
  display: 'grid',
  gridTemplateRows: 'auto minmax(0, 1fr)',
});
const headerClass = css({
  position: 'relative',
  zIndex: 5,
  display: 'flex',
  alignItems: 'center',
  gap: '12px',
  padding: '8px 14px',
});
const titleClass = css({ flex: 1, minWidth: 0, display: 'grid' });
const nameClass = css({ display: 'flex', alignItems: 'center', gap: '7px', minWidth: 0 });
const toolbarClass = css({ display: 'flex', alignItems: 'center', flexShrink: 0 });
// Matches the desktop's remote surface, so the stage lays out the same.
const stageClass = css({
  // Keep floating terminal banners below the header's open settings panel.
  isolation: 'isolate',
  position: 'relative',
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
  overflow: 'hidden',
});
