import type { SessionState } from '../../domain';
import type { DeviceTree, RemoteSession, RemoteTopic } from '../../store/peerNavigation';
import { remoteState } from '../../store/peerNavigation';

// One remote session with the device and place it lives in, for the viewer's
// cross-device surfaces (Home). Built from the same device trees the desktop
// sidebar renders.
export interface RemoteItem {
  tree: DeviceTree;
  topic: RemoteTopic;
  projectName: string | null;
  session: RemoteSession;
  state: SessionState;
}

const EMPTY: Record<SessionState, RemoteItem[]> = {
  errored: [],
  blocked: [],
  finished: [],
  followup: [],
  yourturn: [],
  active: [],
  fresh: [],
  idle: [],
};

// Every online device's sessions, partitioned into the dashboard's state
// buckets. Offline devices contribute nothing: their states can't be trusted.
export function groupRemoteSessions(trees: DeviceTree[], now = Date.now()) {
  const groups = Object.fromEntries(
    Object.keys(EMPTY).map(key => [key, [] as RemoteItem[]]),
  ) as Record<SessionState, RemoteItem[]>;
  for (const tree of trees) {
    if (tree.device.phase !== 'online') continue;
    const places: [RemoteTopic, string | null][] = [
      ...tree.general.map(topic => [topic, null] as [RemoteTopic, null]),
      ...tree.projects.flatMap(project =>
        project.topics.map(topic => [topic, project.name] as [RemoteTopic, string]),
      ),
    ];
    for (const [topic, projectName] of places) {
      for (const session of topic.sessions) {
        const state = remoteState(session, now);
        groups[state].push({ tree, topic, projectName, session, state });
      }
    }
  }
  for (const items of Object.values(groups)) items.sort((a, b) => recency(b) - recency(a));
  return groups;
}

function recency({ session }: RemoteItem) {
  return (
    Date.parse(session.restingSince ?? '') ||
    Date.parse(session.workingSince ?? '') ||
    Date.parse(session.updatedAt ?? '') ||
    0
  );
}

// "harbor-api · Auth", or just the topic for General.
export function placeLabel(item: Pick<RemoteItem, 'topic' | 'projectName'>) {
  return item.projectName ? `${item.projectName} · ${item.topic.title}` : item.topic.title;
}
