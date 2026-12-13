import { useState } from 'react';

import type { LaunchPolicy } from '../../domain';
import type { PeerAction, PeerTarget } from '../../store/peerDevices';
import { peerAgentKind, type RemoteTopic } from '../../store/peerNavigation';
import { Typography } from '../primitives/Typography';
import {
  AgentTiles,
  cancelLinkClass,
  composerColumnClass,
  composerScrollClass,
  eyebrowClass,
  SessionComposer,
} from './CreationComposer';

export function PeerSessionComposer({
  deviceName,
  topic,
  targets,
  pending,
  onCancel,
  send,
}: {
  deviceName: string;
  topic: RemoteTopic;
  targets: PeerTarget[];
  pending: boolean;
  onCancel: () => void;
  send: (action: PeerAction) => Promise<boolean>;
}) {
  const [policy, setPolicy] = useState<LaunchPolicy>({});

  function start(target: PeerTarget) {
    if (pending || topic.id !== target.topicId) return;
    void send({
      kind: 'create',
      projectId: topic.projectId,
      topicId: topic.id,
      agent: target.agent,
      policyRevision: target.policyRevision,
      ...(policy.permission || policy.sandbox ? { launchPolicyOverride: policy } : {}),
      prompt: '',
    });
  }

  return (
    <section
      className={composerScrollClass}
      data-testid="creation-composer"
      data-mode="session"
      aria-busy={pending}
    >
      <div className={composerColumnClass}>
        <Typography
          as="span"
          variant="caption"
          tone="faint"
          uppercase
          className={eyebrowClass}
          style={{ letterSpacing: '0.08em', overflowWrap: 'anywhere' }}
        >
          New session · {topic.label}
        </Typography>
        {targets.length ? (
          <SessionComposer
            destination={`${topic.title} on ${deviceName}`}
            inherited={topic.launchPolicy ?? {}}
            value={policy}
            onChange={setPolicy}
            busy={pending}
          >
            <AgentTiles
              choices={targets.map(target => ({
                kind: peerAgentKind(target.agent),
                displayName: target.agent,
                available: true,
                title: `Start ${target.agent} on ${deviceName}`,
                onPick: () => start(target),
              }))}
              disabled={false}
              busy={pending}
            />
          </SessionComposer>
        ) : (
          <Typography role="status" variant="smallBody" tone="muted">
            {topic.unavailableReason ??
              (topic.projectId
                ? 'Check that the project folder exists and an agent is enabled on that device.'
                : 'Check that an agent is installed and enabled on that device.')}
          </Typography>
        )}
        <button
          type="button"
          className={cancelLinkClass}
          data-testid="cancel-creation"
          disabled={pending}
          onClick={onCancel}
        >
          <Typography as="span" variant="caption" tone="faint">
            Cancel
          </Typography>
        </button>
      </div>
    </section>
  );
}
