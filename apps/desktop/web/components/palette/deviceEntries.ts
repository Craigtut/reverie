import type { PaletteEntry } from '../../domain';
import { peerAgentKind, remoteState, type DeviceTree } from '../../store/peerNavigation';

// Keep each device represented even when one workspace alone fills the result cap.
export function deviceEntries(local: PaletteEntry[], name: string, trees: DeviceTree[]) {
  if (!trees.length) return local;
  const groups: PaletteEntry[][] = [local.map(entry => ({ ...entry, deviceName: name }))];
  for (const { device, topics } of trees) {
    const entries: PaletteEntry[] = [];
    for (const topic of topics.values()) {
      const base = {
        kind: 'remote' as const,
        deviceId: device.id,
        deviceName: device.name,
        topicId: topic.id,
      };
      const online = device.phase === 'online';
      // Topic routes without a session open the composer. Jump to existing
      // work when possible. Empty online topics also explain blocked launches.
      const latest = topic.sessions
        .slice()
        .sort(
          (a, b) =>
            Number(b.status === 'Running') - Number(a.status === 'Running') ||
            (Date.parse(b.updatedAt ?? '') || 0) - (Date.parse(a.updatedAt ?? '') || 0),
        )[0];
      if (latest || (online && device.workspace?.control))
        entries.push({
          ...base,
          title: topic.title,
          sessionId: latest?.id,
          breadcrumb: latest
            ? `${topic.label} · ${topic.sessions.length} session${topic.sessions.length === 1 ? '' : 's'}`
            : `${topic.label} · New session`,
          status: online ? undefined : device.phase,
        });
      for (const session of topic.sessions) {
        const state = remoteState(session);
        entries.push({
          ...base,
          sessionId: session.id,
          title: session.title,
          agentKind: peerAgentKind(session.agent),
          breadcrumb: `${topic.label} · ${session.agent}`,
          status: !online
            ? device.phase
            : state === 'finished'
              ? 'Ready for you'
              : session.approval
                ? 'awaiting_permission'
                : session.status === 'Running'
                  ? session.activity
                  : session.status,
        });
      }
    }
    groups.push(entries);
  }
  const entries: PaletteEntry[] = [];
  let remaining = groups;
  for (let i = 0; remaining.length; i++) {
    remaining = remaining.filter(group => i < group.length);
    for (const group of remaining) entries.push(group[i]);
  }
  return entries;
}
