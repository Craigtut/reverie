import { useDevice } from '../../services/device';
import { DeviceConnection } from '../viewer/DeviceConnection';
import { useEffect, useRef, useState } from 'react';
import type { usePeerState } from '../../hooks/usePeerState';
import type { DeviceTree } from '../../store/peerNavigation';
import { useNavigationStore } from '../../store/navigationStore';
import { Typography } from '../primitives/Typography';
import { primaryComposerButtonClass } from '../primitives/buttons';
import {
  cancelLinkClass,
  composerColumnClass,
  composerScrollClass,
  eyebrowClass,
  heroClass,
  heroInputClass,
  leadClass,
} from './CreationComposer';

export function PeerTopicComposer({
  projectId,
  tree,
  peers,
}: {
  projectId: string;
  tree?: DeviceTree;
  peers: ReturnType<typeof usePeerState>;
}) {
  const project = tree?.projects.find(item => item.id === projectId);
  const device = tree?.device;
  const { role } = useDevice();
  const disconnected = role === 'viewer' && device && device.phase !== 'online';
  const owner = device?.workspace?.machineId;
  const connection = tree?.control?.connection;
  const epoch = peers.state?.viewerEpoch;
  const field = useRef<HTMLInputElement>(null);
  const [title, setTitle] = useState('');
  const [sent, setSent] = useState<{ id: string; epoch: number }>();
  const [error, setError] = useState('');
  const operation = device?.operation;
  const receipt = sent && operation?.operationId === sent.id ? operation : undefined;
  const uncertain = 'Check the project on the other computer before trying again.';
  const cancel = () => useNavigationStore.getState().setSurfaceMode('dashboard');
  useEffect(() => {
    field.current?.focus();
  }, []);
  useEffect(() => {
    if (!sent) return;
    const timer = setTimeout(() => {
      setError(uncertain);
      setSent(undefined);
    }, 20000);
    return () => clearTimeout(timer);
  }, [sent]);
  useEffect(() => {
    if (!sent || !device || !receipt || receipt.status === 'pending') return;
    const navigation = useNavigationStore.getState();
    const selection = navigation.remoteSelection;
    if (selection?.newTopicProjectId !== projectId || selection.deviceId !== device.id) return;
    if (sent.epoch !== epoch || receipt.status !== 'topicCreated' || !receipt.topicId) {
      setError(
        receipt.status === 'rejected'
          ? 'Couldn’t create the topic. Check the project and try again.'
          : uncertain,
      );
      setSent(undefined);
      return;
    }
    // A receipt can arrive one snapshot ahead of the new topic.
    if (tree?.control && project?.topics.some(t => t.id === receipt.topicId)) {
      navigation.openRemote({ deviceId: device.id, topicId: receipt.topicId });
    }
  }, [sent, device, receipt, epoch, projectId, tree, project]);

  const valid = title.trim() && [...title].length <= 160 && !/\p{Cc}/u.test(title);
  const pending = !!sent || peers.busy || operation?.status === 'pending';
  const available = !!connection && !!owner && !!project && epoch != null;
  async function create() {
    if (!valid || !available || pending) return;
    const id = crypto.randomUUID();
    setSent({ id, epoch });
    setError('');
    const accepted = await peers.run({
      command: 'peer_command',
      args: {
        viewerEpoch: epoch,
        request: {
          owner,
          connection,
          operationId: id,
          action: { kind: 'createTopic', projectId, title: title.trim() },
        },
      },
    });
    if (!accepted) {
      setSent(undefined);
      setError(uncertain);
    }
  }
  return (
    <section className={composerScrollClass} data-testid="remote-topic-composer">
      <form
        className={composerColumnClass}
        onSubmit={event => {
          event.preventDefault();
          void create();
        }}
      >
        <Typography variant="caption" tone="faint" uppercase className={eyebrowClass}>
          New topic · {project?.name} · {device?.name}
        </Typography>
        <Typography as="h1" variant="title2" className={heroClass}>
          What are you working on?
        </Typography>
        <input
          ref={field}
          aria-label="Topic name"
          className={heroInputClass}
          placeholder="Name this topic"
          value={title}
          maxLength={160}
          readOnly={!!sent}
          onChange={e => setTitle(e.target.value)}
          onKeyDown={e => {
            if (e.key === 'Escape' && !sent) {
              e.stopPropagation();
              cancel();
            }
          }}
        />
        {disconnected && <DeviceConnection device={device} />}
        {(error || (!available && !disconnected)) && (
          <Typography role="status" variant="smallBody" tone="warn" className={leadClass}>
            {error || device?.error || 'This project is unavailable.'}
          </Typography>
        )}
        <button
          type="submit"
          className={primaryComposerButtonClass}
          disabled={!valid || !available || pending}
        >
          <Typography variant="smallBodyAlt" tone="inherit">
            {sent ? 'Creating…' : 'Create topic'}
          </Typography>
        </button>
        <button type="button" className={cancelLinkClass} onClick={cancel}>
          <Typography variant="smallBody" tone="inherit">
            {sent ? 'Back' : 'Cancel'}
          </Typography>
        </button>
      </form>
    </section>
  );
}
