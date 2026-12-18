import {
  ANK_WEBHOOK_URL,
  INBOUND_DEBOUNCE_MS,
  INBOUND_MAX_AGE_SECS,
  SECRET,
} from './config.mjs';

const inboundDebounceTimers = new Map();
const inboundPendingBuffers = new Map();

export function queueInboundText({
  tenantId,
  chatJid,
  isGroup,
  senderName,
  senderPhone,
  text,
  timestamp,
  fromMe,
}) {
  // CORE-444: Forward recent inbound messages (debounced 2000ms) to ank-server.
  const nowSec = Math.floor(Date.now() / 1000);
  if (!fromMe && timestamp > 0 && nowSec - timestamp < INBOUND_MAX_AGE_SECS && SECRET) {
    const debounceKey = `${tenantId}::${chatJid}`;
    const buf = inboundPendingBuffers.get(debounceKey) || {
      tenant: tenantId,
      chatJid,
      isGroup,
      senderName,
      senderPhone,
      texts: [],
      timestamp,
    };
    buf.texts.push(text);
    buf.timestamp = timestamp;
    inboundPendingBuffers.set(debounceKey, buf);

    const existingTimer = inboundDebounceTimers.get(debounceKey);
    if (existingTimer) clearTimeout(existingTimer);
    const timer = setTimeout(async () => {
      inboundDebounceTimers.delete(debounceKey);
      const payload = inboundPendingBuffers.get(debounceKey);
      inboundPendingBuffers.delete(debounceKey);
      if (!payload) return;
      try {
        await fetch(ANK_WEBHOOK_URL, {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            Authorization: `Bearer ${SECRET}`,
          },
          body: JSON.stringify({
            tenant: payload.tenant,
            chatJid: payload.chatJid,
            isGroup: payload.isGroup,
            senderName: payload.senderName,
            senderPhone: payload.senderPhone,
            text: payload.texts.join('\n'),
            timestamp: payload.timestamp,
          }),
        });
      } catch {
        // Best-effort local webhook
      }
    }, INBOUND_DEBOUNCE_MS);
    inboundDebounceTimers.set(debounceKey, timer);
  }
}
