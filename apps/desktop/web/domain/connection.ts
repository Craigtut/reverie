// Shared TypeScript types for the inter-agent connections feature. These
// mirror the Rust types in `packages/reverie-core/src/connection.rs` and
// `connection_service.rs`, kept hand-typed so the frontend has no codegen
// step. Add a test (or update format/test.ts) whenever the wire shape
// changes so a backend rename surfaces in CI.

import type { AgentKind } from './types';

export type ConnectionStatus = 'requested' | 'open' | 'closed' | 'denied';
export type ConnectionPolicy =
  | 'off'
  | 'always_ask'
  | 'auto_allow_focus'
  | 'auto_allow_project'
  | 'auto_allow_workspace';

export interface RemoteConnection {
  deviceName: string;
  remoteTitle: string;
  localTitle: string;
}

export type ConnectionInitiator =
  | { kind: 'agent'; sessionId: string; remote?: RemoteConnection }
  | { kind: 'user' };

export type ConnectionClosedBy =
  | { kind: 'agent'; sessionId: string }
  | { kind: 'user' }
  | { kind: 'session_ended'; sessionId: string }
  | { kind: 'policy'; reason: string };

export interface PendingRequest {
  requestId: string;
  requestedAt: string;
  expiresAt: string;
}

export interface Connection {
  id: string;
  participantA: string;
  participantB: string;
  initiator: ConnectionInitiator;
  status: ConnectionStatus;
  reasonOpened: string;
  policyAtOpen: ConnectionPolicy;
  topic: string | null;
  createdAt: string;
  acceptedAt: string | null;
  closedAt: string | null;
  closedBy: ConnectionClosedBy | null;
  reasonClosed: string | null;
  pendingRequest: PendingRequest | null;
  sequence: number;
}

export type MessageDelivery =
  | { state: 'handed_off' | 'uncertain'; attemptedAtMs: number }
  | { state: 'paused'; reason: 'interrupted' | 'approval' }
  | { state: 'waiting_for_listener'; agent: 'codex_cli' | 'claude_code' }
  | { state: 'deferred'; retryAtMs: number }
  | {
      state:
        | 'queued'
        | 'acknowledged'
        | 'next_turn'
        | 'closed'
        | 'run_unavailable'
        | 'retrying'
        | 'waiting_for_eligibility';
    };

export function deliveryLabel(delivery: MessageDelivery): string {
  switch (delivery.state) {
    case 'acknowledged':
      return 'Acknowledged';
    case 'handed_off':
      return 'Handed off, awaiting acknowledgement';
    case 'uncertain':
      return 'Handoff unconfirmed. Check before resending.';
    case 'waiting_for_listener':
      return delivery.agent === 'claude_code'
        ? 'Waiting for Claude’s monitor'
        : 'Waiting for Codex';
    case 'paused':
      return delivery.reason === 'interrupted' ? 'Paused after interruption' : 'Waiting for input';
    case 'deferred':
      return 'Next attempt at ' + new Date(delivery.retryAtMs).toLocaleTimeString();
    case 'closed':
      return 'Conversation closed before handoff';
    case 'run_unavailable':
      return 'Recipient session unavailable';
    case 'waiting_for_eligibility':
      return 'Waiting for both sessions to reconnect';
    case 'next_turn':
      return 'Available in the inbox';
    case 'retrying':
      return 'Retrying connection';
    case 'queued':
      return 'Queued';
  }
}

export interface ConnectionMessage {
  delivery?: MessageDelivery;
  replyTo?: string | null;
  id: string;
  connectionId: string;
  fromSession: string;
  toSession: string;
  body: string;
  sentAt: string;
  deliveredAt: string | null;
  sequence: number;
}

export interface ConnectionRequestView {
  connection: Connection;
}

export interface BridgeInstallationStatus {
  mcpInstalled: boolean;
  hookInstalled: boolean;
  mismatchedPaths: boolean;
}

export interface BridgeStatusReport {
  cortex: BridgeInstallationStatus;
  codex: BridgeInstallationStatus;
  claude: BridgeInstallationStatus;
  reverieBridgePath: string;
  preturnHookPath: string;
}

export type BridgeCliKind = 'cortex' | 'codex' | 'claude';

export interface SessionAddress {
  agentKind: AgentKind;
  projectId: string | null;
  projectName: string | null;
  focusId: string;
  focusTitle: string;
  sessionTitle: string;
}

export const CLI_LABELS: Record<BridgeCliKind, { title: string; configPath: string }> = {
  cortex: { title: 'Cortex Code', configPath: '~/.cortex/mcp.json + ~/.cortex/hooks.json' },
  codex: { title: 'Codex CLI', configPath: '~/.codex/config.toml' },
  claude: { title: 'Claude Code', configPath: '~/.claude.json' },
};

/** AgentKind (workspace domain) ↔ BridgeCliKind (installer domain). */
export const AGENT_KIND_TO_BRIDGE_CLI: Record<AgentKind, BridgeCliKind> = {
  cortex_code: 'cortex',
  codex_cli: 'codex',
  claude_code: 'claude',
};
