import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import { SECRET } from './config.mjs';

export function sanitizeTenant(raw) {
  const cleaned = String(raw || 'root').trim();
  if (!/^[a-zA-Z0-9_-]{1,64}$/.test(cleaned)) {
    throw new Error('Invalid tenant identifier');
  }
  return cleaned;
}

export function constantTimeBearerCheck(authHeader) {
  if (!SECRET) return false;
  if (!authHeader || !authHeader.startsWith('Bearer ')) return false;
  const provided = authHeader.slice('Bearer '.length).trim();
  const a = Buffer.from(provided, 'utf8');
  const b = Buffer.from(SECRET, 'utf8');
  if (a.length !== b.length) return false;
  return crypto.timingSafeEqual(a, b);
}

export async function ensurePrivateDir(dirPath) {
  await fs.mkdir(dirPath, { recursive: true, mode: 0o700 });
  if (process.platform !== 'win32') {
    await fs.chmod(dirPath, 0o700).catch(() => {});
  }
}

export async function tightenSecretFilePerms(filePath) {
  if (process.platform !== 'win32') {
    await fs.chmod(filePath, 0o600).catch(() => {});
  }
}

export function normalizePhone(jidOrPhone) {
  const str = String(jidOrPhone || '');
  const left = str.includes('@') ? str.split('@')[0] : str;
  const base = left.includes(':') ? left.split(':')[0] : left;
  return base.replace(/[^0-9]/g, '');
}

export function normalizeSearchText(str) {
  return String(str || '')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .trim()
    .toLowerCase();
}

export function extractRealPhoneFromJid(jid, obj) {
  const candidates = [obj?.jid, obj?.phoneNumber, jid];
  for (const c of candidates) {
    if (!c) continue;
    const s = String(c);
    if (s.endsWith('@lid') || s.endsWith('@g.us')) continue;
    const digits = normalizePhone(s);
    if (digits.length >= 6) return digits;
  }
  return '';
}

export function unwrapMessage(msg) {
  let m = msg;
  while (m) {
    if (m.ephemeralMessage?.message) {
      m = m.ephemeralMessage.message;
      continue;
    }
    if (m.viewOnceMessage?.message) {
      m = m.viewOnceMessage.message;
      continue;
    }
    if (m.viewOnceMessageV2?.message) {
      m = m.viewOnceMessageV2.message;
      continue;
    }
    if (m.documentWithCaptionMessage?.message) {
      m = m.documentWithCaptionMessage.message;
      continue;
    }
    break;
  }
  return m || {};
}

export function extractMessageText(rawMessage) {
  const m = unwrapMessage(rawMessage);
  if (!m) return '';
  if (typeof m.conversation === 'string') return m.conversation;
  if (m.extendedTextMessage?.text) return m.extendedTextMessage.text;
  if (m.imageMessage) {
    return m.imageMessage.caption ? `[Imagen] ${m.imageMessage.caption}` : '[Imagen]';
  }
  if (m.videoMessage) {
    return m.videoMessage.caption ? `[Video] ${m.videoMessage.caption}` : '[Video]';
  }
  if (m.audioMessage) {
    return m.audioMessage.ptt ? '[Audio de voz]' : '[Audio]';
  }
  if (m.documentMessage) {
    const fname = m.documentMessage.fileName || 'archivo';
    return m.documentMessage.caption
      ? `[Documento: ${fname}] ${m.documentMessage.caption}`
      : `[Documento: ${fname}]`;
  }
  if (m.stickerMessage) return '[Sticker]';
  if (m.locationMessage) return '[Ubicación]';
  if (m.contactMessage?.displayName) return `[Contacto: ${m.contactMessage.displayName}]`;
  if (m.buttonsResponseMessage?.selectedDisplayText) {
    return m.buttonsResponseMessage.selectedDisplayText;
  }
  if (m.listResponseMessage?.title) return m.listResponseMessage.title;
  return '';
}

export function toTimestampSec(ts) {
  if (!ts) return Math.floor(Date.now() / 1000);
  if (typeof ts === 'number') return ts > 1e12 ? Math.floor(ts / 1000) : ts;
  if (typeof ts === 'object' && typeof ts.low === 'number') return ts.low;
  const parsed = Number(ts);
  return Number.isFinite(parsed) && parsed > 0
    ? parsed > 1e12
      ? Math.floor(parsed / 1000)
      : parsed
    : Math.floor(Date.now() / 1000);
}
