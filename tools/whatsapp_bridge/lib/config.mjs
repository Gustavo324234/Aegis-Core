import path from 'node:path';

export const PORT = Number(process.env.WA_BRIDGE_PORT || 8100);
export const HOST = '127.0.0.1';
export const SECRET = process.env.WA_BRIDGE_SECRET || '';
export const ANK_WEBHOOK_URL =
  process.env.ANK_WEBHOOK_URL ||
  `http://127.0.0.1:${process.env.ANK_HTTP_PORT || 3000}/api/whatsapp/internal/inbound`;
export const INBOUND_DEBOUNCE_MS = 2000;
export const INBOUND_MAX_AGE_SECS = 120;
export const BASE_DATA_DIR = path.resolve(
  process.env.WA_DATA_DIR || path.join(process.cwd(), '.sessions')
);

export const MAX_CHATS = 300;
export const MAX_CONTACTS = 2000;
export const MAX_MESSAGES_PER_CHAT = 60;
export const MIN_BRIDGE_SEND_GAP_MS = 1500;
