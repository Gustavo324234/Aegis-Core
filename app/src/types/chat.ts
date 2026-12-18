export type Role = 'user' | 'assistant';

export type SyncDeliveryStatus = 'synced' | 'pending' | 'syncing' | 'failed';

export interface ChatMessage {
  id: string;
  role: Role;
  content: string;
  isStreaming: boolean;
  timestamp: number;
  proactiveProposalId?: number;
  clientMsgId?: string;
  syncStatus?: SyncDeliveryStatus;
}

export type UiState<T> =
  | { status: 'idle' }
  | { status: 'loading' }
  | { status: 'success'; data: T }
  | { status: 'error'; message: string };
