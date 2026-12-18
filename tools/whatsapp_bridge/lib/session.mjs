import fs from 'node:fs/promises';
import path from 'node:path';
import {
  BASE_DATA_DIR,
  MAX_CHATS,
  MAX_CONTACTS,
  MAX_MESSAGES_PER_CHAT,
  MIN_BRIDGE_SEND_GAP_MS,
} from './config.mjs';
import {
  ensurePrivateDir,
  tightenSecretFilePerms,
  normalizePhone,
  extractRealPhoneFromJid,
  extractMessageText,
  toTimestampSec,
} from './utils.mjs';
import { loadWhatsAppDeps } from './deps.mjs';
import { queueInboundText } from './inbound.mjs';
import {
  buildMergedDirectory,
  listChats,
  listContacts,
  resolveTarget,
} from './directory.mjs';

export class TenantWhatsAppSession {
  constructor(tenantId) {
    this.tenantId = tenantId;
    this.baseDir = path.join(BASE_DATA_DIR, tenantId);
    this.authDir = path.join(this.baseDir, 'auth');
    this.storePath = path.join(this.baseDir, 'store.json');
    this.sock = null;
    this.status = 'disconnected'; // disconnected | connecting | qr_ready | connected | logged_out
    this.qrText = null;
    this.qrDataUrl = null;
    this.qrUpdatedAt = null;
    this.lastError = null;
    this.userJid = null;
    this.userName = null;
    this.phone = null;
    this.reconnectTimer = null;
    this.reconnectAttempt = 0;
    this.manualStop = false;
    this.connectingPromise = null;
    this.lastSendAtMs = 0;
    this.chats = new Map(); // jid -> { jid, name, phone, isGroup, unreadCount, lastMessageTs, lastMessage }
    this.contacts = new Map(); // jid -> { jid, name, notify, verifiedName, phone }
    this.messages = new Map(); // chatJid -> Array<{ id, fromMe, senderJid, senderName, text, timestamp }>
    this.saveTimer = null;
    this.storeLoaded = false;
  }

  async ensureLoaded() {
    if (this.storeLoaded) return;
    this.storeLoaded = true;
    await ensurePrivateDir(this.baseDir);
    await ensurePrivateDir(this.authDir);
    await tightenSecretFilePerms(this.storePath);
    await tightenSecretFilePerms(path.join(this.authDir, 'creds.json'));
    try {
      const raw = await fs.readFile(this.storePath, 'utf8');
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed.chats)) {
        for (const c of parsed.chats) {
          if (c?.jid) this.chats.set(c.jid, c);
        }
      }
      if (Array.isArray(parsed.contacts)) {
        for (const c of parsed.contacts) {
          if (c?.jid) this.contacts.set(c.jid, c);
        }
      }
      if (parsed.messages && typeof parsed.messages === 'object') {
        for (const [jid, msgs] of Object.entries(parsed.messages)) {
          if (Array.isArray(msgs)) {
            this.messages.set(jid, msgs.slice(-MAX_MESSAGES_PER_CHAT));
          }
        }
      }
    } catch {
      // Fresh store
    }
  }

  scheduleSave() {
    if (this.saveTimer) return;
    this.saveTimer = setTimeout(() => {
      this.saveTimer = null;
      this.persistStore().catch(() => {});
    }, 1000);
  }

  async persistStore() {
    await ensurePrivateDir(this.baseDir);
    const sortedChats = [...this.chats.values()]
      .sort((a, b) => (b.lastMessageTs || 0) - (a.lastMessageTs || 0))
      .slice(0, MAX_CHATS);
    const keepJids = new Set(sortedChats.map((c) => c.jid));
    const messagesObj = {};
    for (const [jid, list] of this.messages.entries()) {
      if (keepJids.has(jid) || list.length > 0) {
        messagesObj[jid] = list.slice(-MAX_MESSAGES_PER_CHAT);
      }
    }
    const sortedContacts = [...this.contacts.values()]
      .sort((a, b) => {
        const aScore = (a.name ? 4 : 0) + (a.verifiedName ? 2 : 0) + (a.notify ? 1 : 0);
        const bScore = (b.name ? 4 : 0) + (b.verifiedName ? 2 : 0) + (b.notify ? 1 : 0);
        return bScore - aScore;
      })
      .slice(0, MAX_CONTACTS);
    const payload = {
      chats: sortedChats,
      contacts: sortedContacts,
      messages: messagesObj,
    };
    const tmpPath = `${this.storePath}.tmp`;
    await fs.writeFile(tmpPath, JSON.stringify(payload), { encoding: 'utf8', mode: 0o600 });
    await fs.rename(tmpPath, this.storePath);
    await tightenSecretFilePerms(this.storePath);
  }

  async hasSavedCreds() {
    try {
      await fs.access(path.join(this.authDir, 'creds.json'));
      return true;
    } catch {
      return false;
    }
  }

  upsertContact(c) {
    if (!c?.id) return;
    const jid = c.id;
    const prev = this.contacts.get(jid) || { jid, phone: '' };
    const lid = c.lid || (jid.endsWith('@lid') ? jid : prev.lid || '');
    const phoneJid =
      c.jid && !String(c.jid).endsWith('@lid')
        ? c.jid
        : jid.endsWith('@s.whatsapp.net')
          ? jid
          : prev.phoneJid || '';
    const phone = extractRealPhoneFromJid(jid, c) || prev.phone || '';
    const next = {
      jid,
      lid,
      phoneJid: phoneJid || (phone ? `${phone}@s.whatsapp.net` : ''),
      phone,
      name: c.name || prev.name || '',
      notify: c.notify || prev.notify || '',
      verifiedName: c.verifiedName || prev.verifiedName || '',
    };
    this.contacts.set(jid, next);
    const bestName = next.name || next.verifiedName || next.notify;
    for (const targetJid of [jid, next.phoneJid].filter(Boolean)) {
      const chat = this.chats.get(targetJid);
      if (chat) {
        if (bestName && (!chat.name || chat.name === chat.phone || chat.name === chat.jid)) {
          chat.name = bestName;
        }
        if (phone && !chat.phone) {
          chat.phone = phone;
        }
      }
    }
  }

  displayNameFor(jid, fallbackPushName = '') {
    const contact = this.contacts.get(jid);
    const chat = this.chats.get(jid);
    const candidate =
      chat?.name ||
      contact?.name ||
      contact?.verifiedName ||
      contact?.notify ||
      fallbackPushName ||
      normalizePhone(jid) ||
      jid;
    return String(candidate);
  }

  recordMessage(msg) {
    const key = msg?.key;
    if (!key?.remoteJid) return;
    const chatJid = key.remoteJid;
    if (chatJid === 'status@broadcast') return;

    const text = extractMessageText(msg.message);
    if (!text) return;

    const timestamp = toTimestampSec(msg.messageTimestamp);
    const fromMe = Boolean(key.fromMe);
    const senderJid = fromMe
      ? this.userJid || chatJid
      : key.participant || chatJid;
    const pushName = msg.pushName || '';
    if (!fromMe && pushName) {
      this.upsertContact({ id: senderJid, notify: pushName });
    }
    const senderName = fromMe
      ? this.userName || 'Yo'
      : this.displayNameFor(senderJid, pushName);

    const existingChat = this.chats.get(chatJid) || {
      jid: chatJid,
      name: this.displayNameFor(chatJid, !chatJid.endsWith('@g.us') && !fromMe ? pushName : ''),
      phone: chatJid.endsWith('@g.us') ? '' : normalizePhone(chatJid),
      isGroup: chatJid.endsWith('@g.us'),
      unreadCount: 0,
      lastMessageTs: 0,
      lastMessage: '',
    };

    if (!existingChat.isGroup && !fromMe && pushName && existingChat.name === existingChat.phone) {
      existingChat.name = pushName;
    }

    if (timestamp >= (existingChat.lastMessageTs || 0)) {
      existingChat.lastMessageTs = timestamp;
      existingChat.lastMessage = text.slice(0, 200);
    }
    if (!fromMe) {
      existingChat.unreadCount = (existingChat.unreadCount || 0) + 1;
    }
    this.chats.set(chatJid, existingChat);

    const list = this.messages.get(chatJid) || [];
    const msgId = key.id || `${timestamp}-${list.length}`;
    if (!list.some((m) => m.id === msgId)) {
      list.push({
        id: msgId,
        fromMe,
        senderJid,
        senderName,
        text,
        timestamp,
      });
      list.sort((a, b) => a.timestamp - b.timestamp);
      if (list.length > MAX_MESSAGES_PER_CHAT) {
        list.splice(0, list.length - MAX_MESSAGES_PER_CHAT);
      }
      this.messages.set(chatJid, list);
    }

    this.scheduleSave();
    // CORE-444: Forward recent inbound messages (debounced 2000ms) to ank-server.
    queueInboundText({
      tenantId: this.tenantId,
      chatJid,
      isGroup: existingChat.isGroup,
      senderName,
      senderPhone: existingChat.phone || normalizePhone(senderJid),
      text,
      timestamp,
      fromMe,
    });
  }

  getStatusSnapshot() {
    return {
      tenant_id: this.tenantId,
      status: this.status,
      connected: this.status === 'connected',
      phone: this.phone,
      name: this.userName,
      jid: this.userJid,
      qr_data_url: this.qrDataUrl,
      qr_text: this.qrText,
      qr_updated_at: this.qrUpdatedAt,
      last_error: this.lastError,
      chats_count: this.chats.size,
    };
  }

  async connect() {
    if (this.status === 'connected' && this.sock) {
      return this.getStatusSnapshot();
    }

    this.manualStop = false;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }

    if (!this.connectingPromise) {
      this.status = 'connecting';
      this.lastError = null;
      this.connectingPromise = (async () => {
        try {
          await this.ensureLoaded();
          const {
            Boom,
            makeWASocket,
            DisconnectReason,
            fetchLatestBaileysVersion,
            useMultiFileAuthState,
            QRCode,
            logger,
          } = await loadWhatsAppDeps();

          const { state, saveCreds } = await useMultiFileAuthState(this.authDir);
          let version;
          try {
            const latest = await fetchLatestBaileysVersion();
            version = latest.version;
          } catch {
            version = undefined;
          }

          if (this.sock) {
            try {
              this.sock.end(undefined);
            } catch {}
            this.sock = null;
          }

          const sock = makeWASocket({
            version,
            auth: state,
            logger,
            printQRInTerminal: false,
            browser: ['Aegis OS', 'Chrome', '126.0.0'],
            markOnlineOnConnect: false,
            syncFullHistory: false,
          });
          this.sock = sock;

          sock.ev.on('creds.update', async () => {
            await saveCreds();
            await tightenSecretFilePerms(path.join(this.authDir, 'creds.json'));
          });

          sock.ev.on('contacts.upsert', (list) => {
            for (const c of list || []) this.upsertContact(c);
            this.scheduleSave();
          });
          sock.ev.on('contacts.update', (list) => {
            for (const c of list || []) this.upsertContact(c);
            this.scheduleSave();
          });
          sock.ev.on('chats.upsert', (list) => {
            for (const c of list || []) {
              if (!c?.id || c.id === 'status@broadcast') continue;
              const prev = this.chats.get(c.id) || {
                jid: c.id,
                name: this.displayNameFor(c.id),
                phone: c.id.endsWith('@g.us') ? '' : normalizePhone(c.id),
                isGroup: c.id.endsWith('@g.us'),
                unreadCount: 0,
                lastMessageTs: 0,
                lastMessage: '',
              };
              this.chats.set(c.id, {
                ...prev,
                name: c.name || prev.name,
                unreadCount: typeof c.unreadCount === 'number' ? c.unreadCount : prev.unreadCount,
                lastMessageTs: c.conversationTimestamp
                  ? Math.max(prev.lastMessageTs || 0, toTimestampSec(c.conversationTimestamp))
                  : prev.lastMessageTs,
              });
            }
            this.scheduleSave();
          });
          sock.ev.on('messaging-history.set', ({ chats, contacts, messages }) => {
            for (const c of contacts || []) this.upsertContact(c);
            for (const c of chats || []) {
              if (!c?.id || c.id === 'status@broadcast') continue;
              const isGroup = c.id.endsWith('@g.us');
              const rawTs = c.conversationTimestamp || c.lastMsgTimestamp || c.t || 0;
              const parsedTs = rawTs ? toTimestampSec(rawTs) : 0;
              const prev = this.chats.get(c.id) || {
                jid: c.id,
                name: this.displayNameFor(c.id),
                phone: isGroup ? '' : extractRealPhoneFromJid(c.id, c),
                isGroup,
                unreadCount: 0,
                lastMessageTs: 0,
                lastMessage: '',
              };
              const nextName =
                c.name ||
                (prev.name && prev.name !== c.id ? prev.name : this.displayNameFor(c.id));
              this.chats.set(c.id, {
                ...prev,
                name: nextName || prev.name,
                phone: prev.phone || (isGroup ? '' : extractRealPhoneFromJid(c.id, c)),
                lastMessageTs: Math.max(prev.lastMessageTs || 0, parsedTs),
                unreadCount: typeof c.unreadCount === 'number' ? c.unreadCount : prev.unreadCount,
              });
            }
            for (const m of messages || []) this.recordMessage(m);
            this.scheduleSave();
          });

          sock.ev.on('messages.upsert', ({ messages }) => {
            for (const m of messages || []) this.recordMessage(m);
          });

          sock.ev.on('connection.update', async (update) => {
            if (this.sock !== sock) return;
            const { connection, lastDisconnect, qr } = update;

            if (qr) {
              this.qrText = qr;
              try {
                this.qrDataUrl = await QRCode.toDataURL(qr, { width: 280, margin: 2 });
              } catch {
                this.qrDataUrl = null;
              }
              this.qrUpdatedAt = Date.now();
              this.status = 'qr_ready';
            }

            if (connection === 'open') {
              this.reconnectAttempt = 0;
              this.qrText = null;
              this.qrDataUrl = null;
              this.lastError = null;
              this.status = 'connected';
              this.userJid = sock.user?.id || null;
              this.userName = sock.user?.name || null;
              this.phone = normalizePhone(sock.user?.id || '') || null;
              try {
                const groups = await sock.groupFetchAllParticipating();
                for (const g of Object.values(groups || {})) {
                  const prev = this.chats.get(g.id) || {
                    jid: g.id,
                    name: g.subject || g.id,
                    phone: '',
                    isGroup: true,
                    unreadCount: 0,
                    lastMessageTs: 0,
                    lastMessage: '',
                  };
                  prev.name = g.subject || prev.name;
                  this.chats.set(g.id, prev);
                }
                this.scheduleSave();
              } catch {
                // Non-fatal group metadata fetch
              }
            }

            if (connection === 'close') {
              const errObj = lastDisconnect?.error;
              const statusCode =
                errObj instanceof Boom
                  ? errObj.output?.statusCode
                  : errObj?.output?.statusCode;
              const loggedOut = statusCode === DisconnectReason.loggedOut || statusCode === 401;

              if (this.manualStop) {
                this.status = 'disconnected';
                this.qrText = null;
                this.qrDataUrl = null;
                return;
              }

              if (loggedOut) {
                this.status = 'logged_out';
                this.qrText = null;
                this.qrDataUrl = null;
                this.lastError = 'Sesión cerrada desde WhatsApp en tu teléfono.';
                this.sock = null;
                await fs.rm(this.authDir, { recursive: true, force: true }).catch(() => {});
                await ensurePrivateDir(this.authDir).catch(() => {});
                return;
              }

              this.status = 'connecting';
              this.lastError = errObj?.message || `Reconectando (código ${statusCode || 'desconocido'})`;
              this.reconnectAttempt += 1;
              const delayMs = Math.min(1500 * Math.pow(1.6, Math.min(this.reconnectAttempt, 5)), 15000);
              if (!this.reconnectTimer) {
                this.reconnectTimer = setTimeout(() => {
                  this.reconnectTimer = null;
                  this.connect().catch(() => {});
                }, delayMs);
              }
            }
          });
        } catch (err) {
          this.status = 'disconnected';
          this.lastError = err?.message || String(err);
        } finally {
          this.connectingPromise = null;
        }
      })();
    }

    // Wait briefly (up to 3.5s) so the HTTP caller returns promptly while cold ESM imports finish in background.
    const deadline = Date.now() + 3500;
    while (Date.now() < deadline) {
      if (this.status === 'qr_ready' || this.status === 'connected' || this.status === 'logged_out') {
        break;
      }
      if (!this.connectingPromise && this.status === 'disconnected') {
        break;
      }
      await new Promise((r) => setTimeout(r, 150));
    }

    return this.getStatusSnapshot();
  }

  async disconnect(logout = false) {
    this.manualStop = true;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    const sock = this.sock;
    this.sock = null;
    this.qrText = null;
    this.qrDataUrl = null;
    this.status = logout ? 'logged_out' : 'disconnected';

    if (sock) {
      try {
        if (logout) {
          await sock.logout();
        } else {
          sock.end(undefined);
        }
      } catch {
        try {
          sock.end(undefined);
        } catch {}
      }
    }

    if (logout) {
      this.userJid = null;
      this.userName = null;
      this.phone = null;
      await fs.rm(this.authDir, { recursive: true, force: true }).catch(() => {});
      await ensurePrivateDir(this.authDir).catch(() => {});
    }

    await this.persistStore().catch(() => {});
    return this.getStatusSnapshot();
  }


  buildMergedDirectory() {
    return buildMergedDirectory(this);
  }

  listChats(search = '', limit = 20) {
    return listChats(this, search, limit);
  }

  listContacts(search = '', limit = 50) {
    return listContacts(this, search, limit);
  }

  async resolveTarget(target) {
    return resolveTarget(this, target);
  }

  async readMessages(chatQuery, limit = 20) {
    const resolved = await this.resolveTarget(chatQuery);
    const msgs = (this.messages.get(resolved.jid) || []).slice(
      -Math.min(Math.max(Number(limit) || 20, 1), MAX_MESSAGES_PER_CHAT)
    );
    const chat = this.chats.get(resolved.jid);
    if (chat) {
      chat.unreadCount = 0;
      this.scheduleSave();
    }
    return {
      chat: {
        jid: resolved.jid,
        name: resolved.label,
        phone: normalizePhone(resolved.jid),
      },
      count: msgs.length,
      messages: msgs,
    };
  }

  async sendMessage(to, text) {
    if (!this.sock || this.status !== 'connected') {
      throw new Error('WhatsApp no está conectado. Escaneá el QR en Settings → Cuentas Conectadas.');
    }
    const cleanText = String(text || '').trim();
    if (!cleanText) {
      throw new Error('El texto del mensaje no puede estar vacío.');
    }

    const elapsed = Date.now() - this.lastSendAtMs;
    if (elapsed < MIN_BRIDGE_SEND_GAP_MS) {
      await new Promise((r) => setTimeout(r, MIN_BRIDGE_SEND_GAP_MS - elapsed));
    }

    const resolved = await this.resolveTarget(to);
    const sent = await this.sock.sendMessage(resolved.jid, { text: cleanText });
    this.lastSendAtMs = Date.now();
    if (sent) {
      this.recordMessage({
        key: sent.key || { remoteJid: resolved.jid, fromMe: true, id: `local-${Date.now()}` },
        message: sent.message || { conversation: cleanText },
        messageTimestamp: Math.floor(Date.now() / 1000),
      });
    }
    return {
      status: 'sent',
      message_id: sent?.key?.id || null,
      to_jid: resolved.jid,
      to_label: resolved.label,
      text: cleanText,
    };
  }
}

export const sessions = new Map();

export function getSession(tenantId) {
  let s = sessions.get(tenantId);
  if (!s) {
    s = new TenantWhatsAppSession(tenantId);
    sessions.set(tenantId, s);
  }
  return s;
}
