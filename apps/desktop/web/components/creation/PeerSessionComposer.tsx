import { useState } from 'react';

import type { LaunchPolicy } from '../../domain';
import { LaunchPolicyFields } from '../primitives/LaunchPolicyFields';
import type { PeerAction, PeerTarget } from '../../store/peerDevices';
import { peerAgentKind, type RemoteTopic } from '../../store/peerNavigation';
import { css } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';
import {
  AgentTiles,
  cancelLinkClass,
  composerColumnClass,
  composerScrollClass,
  eyebrowClass,
  heroClass,
  heroFieldClass,
  leadClass,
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
  const [prompt, setPrompt] = useState('');
  const tooLong = new TextEncoder().encode(prompt).length > 8192;
  const hasPromptField = targets.some(target => target.supportsInitialPrompt) || prompt.length > 0;
  const needsEmptyPrompt = (target: PeerTarget) => !!prompt && !target.supportsInitialPrompt;

  // The tile click chooses the current offer and starts the session in one step.
  function start(target: PeerTarget) {
    if (tooLong || pending || needsEmptyPrompt(target) || topic.id !== target.topicId) return;
    // Retain the draft until the parent opens the session on receipt.
    void send({
      kind: 'create',
      projectId: topic.projectId,
      topicId: topic.id,
      agent: target.agent,
      policyRevision: target.policyRevision,
      ...(policy.permission || policy.sandbox ? { launchPolicyOverride: policy } : {}),
      prompt,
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
        <Typography as="h1" variant="title2" tone="default" className={heroClass}>
          Start a session
        </Typography>
        <Typography as="p" variant="smallBody" tone="faint" className={leadClass}>
          {targets.length
            ? `Pick an agent. It opens in ${topic.title} on ${deviceName}.`
            : `No agents are available for this topic on ${deviceName}.`}
        </Typography>
        {targets.length ? (
          <AgentTiles
            choices={targets.map(target => ({
              kind: peerAgentKind(target.agent),
              displayName: target.agent,
              available: !needsEmptyPrompt(target),
              disabledReason: 'Clear the prompt',
              title: needsEmptyPrompt(target)
                ? `Clear the initial prompt to start ${target.agent}`
                : `Start ${target.agent} on ${deviceName}`,
              onPick: () => start(target),
            }))}
            disabled={tooLong}
            busy={pending}
          />
        ) : (
          <Typography role="status" variant="smallBody" tone="muted">
            {topic.unavailableReason ??
              (topic.projectId
                ? 'Check that the project folder exists and an agent is enabled on that device.'
                : 'Check that an agent is installed and enabled on that device.')}
          </Typography>
        )}
        {targets.length > 0 && (
          <LaunchPolicyFields
            value={policy}
            inherited={topic.launchPolicy ?? {}}
            onChange={setPolicy}
            disabled={pending}
          />
        )}
        <details className={detailsClass} hidden={!hasPromptField}>
          <summary>
            <Typography variant="caption" tone="muted">
              Initial prompt (optional)
            </Typography>
          </summary>
          <Typography as="label" variant="body" selectable>
            <textarea
              aria-label="Initial prompt"
              placeholder="What should the agent work on?"
              className={`${heroFieldClass} ${promptClass}`}
              style={{ color: 'inherit' }}
              rows={4}
              value={prompt}
              disabled={pending}
              onChange={event => setPrompt(event.currentTarget.value)}
              aria-invalid={tooLong}
            />
          </Typography>
          {tooLong && (
            <Typography role="alert" variant="caption" tone="bad">
              Shorten the prompt to 8,192 bytes or less.
            </Typography>
          )}
        </details>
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

const promptClass = css({
  display: 'block',
  minHeight: '90px',
  resize: 'vertical',
  padding: '12px 14px',
  font: 'inherit',
});

const detailsClass = css({
  width: '100%',
  '& summary': { cursor: 'pointer' },
  '&[open] summary': { marginBottom: '8px' },
});
