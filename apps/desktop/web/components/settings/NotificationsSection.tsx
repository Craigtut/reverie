import { type ReactNode, useState } from 'react';

import { css } from '../../styled-system/css';
import type { NoticePreferences } from '../../domain';
import { sendTestNotice, setNoticePreferences } from '../../services/shellApi';
import { useShellStore } from '../../store';
import { Switch } from '../primitives/Switch';
import { Typography } from '../primitives/Typography';
import { secondaryComposerButtonClass } from '../primitives/buttons';

// Mirrors reverie-core's NoticePreferences::default, for fixtures and workspaces
// loaded before the backend sent preferences.
const DEFAULT_PREFERENCES: NoticePreferences = {
  enabled: true,
  agentAttention: true,
  permission: true,
  question: true,
  errored: true,
  finished: false,
  sound: true,
};

type KindKey = Exclude<keyof NoticePreferences, 'enabled' | 'sound'>;

const KINDS: { key: KindKey; label: string; detail: string }[] = [
  {
    key: 'agentAttention',
    label: 'An agent calls for you',
    detail: 'The agent flagged that it needs your answer, decision or review, even mid-task.',
  },
  {
    key: 'permission',
    label: 'Permission requests',
    detail: 'The agent is blocked until you approve or deny a tool.',
  },
  {
    key: 'question',
    label: 'Questions and plan approvals',
    detail: 'The agent stopped to ask you something in its own picker.',
  },
  {
    key: 'errored',
    label: 'Errors',
    detail: "The agent hit an error it can't recover from.",
  },
  {
    key: 'finished',
    label: 'Finished turns',
    detail: 'Quieter: also notify when an agent finishes and is waiting for you.',
  },
];

// System notifications for sessions that need you. Self-contained: reads the
// stored preferences from the shell snapshot and writes them back through the
// backend, which also applies them to the live notice router.
export function NotificationsSection() {
  const stored = useShellStore(s => s.shell.workspace.noticePreferences);
  const setShell = useShellStore(s => s.setShell);
  const preferences = { ...DEFAULT_PREFERENCES, ...stored };
  const [testResult, setTestResult] = useState<string | null>(null);

  const update = (patch: Partial<NoticePreferences>) => {
    void setNoticePreferences({ ...preferences, ...patch })
      .then(setShell)
      .catch(() => {
        /* the command reports its own failure; keep the prior state */
      });
  };

  const sendTest = () => {
    void sendTestNotice()
      .then(backend => setTestResult(testResultCopy(backend)))
      .catch(() => setTestResult("Couldn't send a test notification."));
  };

  return (
    <section className={groupClass} aria-labelledby="settings-notifications-label">
      <Typography
        as="h2"
        id="settings-notifications-label"
        variant="tiny"
        tone="faint"
        uppercase
        style={{ letterSpacing: '0.12em' }}
      >
        Notifications
      </Typography>
      <ul className={listClass}>
        <Row
          label="Notify me when a session needs me"
          detail="A system notification when a session needs you while you're in another app. Click it to jump straight to that session."
        >
          <Switch
            checked={preferences.enabled}
            onChange={enabled => update({ enabled })}
            ariaLabel="Notify me when a session needs me"
            testId="settings-notifications-toggle"
          />
        </Row>
        {preferences.enabled ? (
          <>
            {KINDS.map(kind => (
              <Row key={kind.key} label={kind.label} detail={kind.detail} nested>
                <Switch
                  checked={preferences[kind.key]}
                  onChange={next => update({ [kind.key]: next })}
                  ariaLabel={kind.label}
                  testId={`settings-notifications-${kind.key}`}
                />
              </Row>
            ))}
            <Row label="Play a sound" detail="Uses the system's notification sound." nested>
              <Switch
                checked={preferences.sound}
                onChange={sound => update({ sound })}
                ariaLabel="Play a sound"
                testId="settings-notifications-sound"
              />
            </Row>
          </>
        ) : null}
      </ul>
      <div className={testRowClass}>
        <button
          type="button"
          className={secondaryComposerButtonClass}
          onClick={sendTest}
          data-testid="settings-notifications-test"
        >
          <Typography as="span" variant="caption" tone="inherit">
            Send a test notification
          </Typography>
        </button>
        {testResult ? (
          <Typography as="span" variant="caption" tone="faint" style={{ lineHeight: 1.5 }}>
            {testResult}
          </Typography>
        ) : null}
      </div>
    </section>
  );
}

function Row({
  label,
  detail,
  nested = false,
  children,
}: {
  label: string;
  detail: string;
  nested?: boolean;
  children: ReactNode;
}) {
  return (
    <li className={rowClass} data-nested={nested || undefined}>
      <div className={rowTextClass}>
        <Typography
          as="span"
          variant="smallBody"
          tone="default"
          style={{ letterSpacing: '-0.005em' }}
        >
          {label}
        </Typography>
        <Typography as="span" variant="caption" tone="faint" style={{ lineHeight: 1.5 }}>
          {detail}
        </Typography>
      </div>
      {children}
    </li>
  );
}

function testResultCopy(backend: string): string {
  switch (backend) {
    case 'native':
      return 'Sent. If nothing appeared, allow Reverie in System Settings > Notifications.';
    case 'script':
      return "Sent through Script Editor (development build). Clicking it won't open a session.";
    case 'toast':
      return 'Sent. If nothing appeared, check Windows notification settings for Reverie.';
    default:
      return "System notifications aren't available on this platform.";
  }
}

const groupClass = css({
  display: 'grid',
  gap: '12px',
});

const listClass = css({
  listStyle: 'none',
  margin: 0,
  padding: 0,
  display: 'grid',
  borderTop: '1px solid var(--line-faint)',
  borderBottom: '1px solid var(--line-faint)',
});

const rowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '24px',
  padding: '18px 4px',
  borderTop: '1px solid var(--line-faint)',
  _first: { borderTop: 'none' },
  '&[data-nested]': { padding: '12px 4px 12px 20px' },
});

const rowTextClass = css({
  flex: 1,
  minWidth: 0,
  display: 'grid',
  gap: '3px',
});

const testRowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '14px',
  flexWrap: 'wrap',
});
