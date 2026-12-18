import {
  normalizePhone,
  normalizeSearchText,
  extractRealPhoneFromJid,
} from './utils.mjs';

export function buildMergedDirectory(session) {
  const merged = new Map();

  const canonicalKeyForChat = (c) => {
    if (c.isGroup) return c.jid;
    const phone = c.phone || extractRealPhoneFromJid(c.jid, c);
    return phone || c.jid;
  };

  for (const c of session.chats.values()) {
    const key = canonicalKeyForChat(c);
    const existing = merged.get(key);
    const phone = c.isGroup ? '' : c.phone || extractRealPhoneFromJid(c.jid, c);
    const name = c.name || session.displayNameFor(c.jid, phone ? `+${phone}` : c.jid);
    if (!existing) {
      merged.set(key, {
        jid: phone && c.jid.endsWith('@lid') ? `${phone}@s.whatsapp.net` : c.jid,
        name,
        phone,
        isGroup: Boolean(c.isGroup),
        unreadCount: c.unreadCount || 0,
        lastMessageTs: c.lastMessageTs || 0,
        lastMessage: c.lastMessage || '',
      });
    } else {
      if ((c.lastMessageTs || 0) > (existing.lastMessageTs || 0)) {
        existing.lastMessageTs = c.lastMessageTs || 0;
        existing.lastMessage = c.lastMessage || existing.lastMessage;
      }
      if (
        name &&
        (!existing.name || existing.name === existing.jid || existing.name === `+${existing.phone}`)
      ) {
        existing.name = name;
      }
      if (!existing.phone && phone) existing.phone = phone;
      if (existing.jid.endsWith('@lid') && !c.jid.endsWith('@lid')) {
        existing.jid = c.jid;
      }
      existing.unreadCount = Math.max(existing.unreadCount || 0, c.unreadCount || 0);
    }
  }

  for (const contact of session.contacts.values()) {
    const bestName = contact.name || contact.verifiedName || contact.notify || '';
    const phone = contact.phone || extractRealPhoneFromJid(contact.jid, contact);
    const bestJid =
      contact.phoneJid || (phone ? `${phone}@s.whatsapp.net` : '') || contact.jid;
    if (!bestName && !phone) continue;
    const key = phone || bestJid;
    const existing = merged.get(key);
    if (existing) {
      if (
        bestName &&
        (!existing.name ||
          existing.name === existing.jid ||
          existing.name === existing.phone ||
          existing.name === `+${existing.phone}`)
      ) {
        existing.name = bestName;
      }
      const extraNames = [contact.name, contact.verifiedName, contact.notify].filter(Boolean);
      if (extraNames.length) {
        existing._aliases = [...new Set([...(existing._aliases || []), ...extraNames])];
      }
      if (!existing.phone && phone) existing.phone = phone;
      if (existing.jid.endsWith('@lid') && bestJid && !bestJid.endsWith('@lid')) {
        existing.jid = bestJid;
      }
    } else {
      merged.set(key, {
        jid: bestJid,
        name: bestName || `+${phone}`,
        phone,
        isGroup: false,
        unreadCount: 0,
        lastMessageTs: 0,
        lastMessage: '',
        _aliases: [contact.name, contact.verifiedName, contact.notify].filter(Boolean),
      });
    }
  }

  return [...merged.values()];
}

export function listChats(session, search = '', limit = 20) {
  const qNorm = normalizeSearchText(search);
  const digits = normalizePhone(search);
  const items = buildMergedDirectory(session)
    .filter((c) => {
      if (!qNorm) return true;
      const names = [c.name, ...(c._aliases || [])].filter(Boolean);
      if (names.some((n) => normalizeSearchText(n).includes(qNorm))) return true;
      if (normalizeSearchText(c.jid).includes(qNorm)) return true;
      if (digits && (c.phone || '').includes(digits)) return true;
      return false;
    })
    .sort((a, b) => {
      if (qNorm) {
        const bestRank = (entry) => {
          const names = [entry.name, ...(entry._aliases || [])]
            .map(normalizeSearchText)
            .filter(Boolean);
          if (names.some((n) => n === qNorm)) return 2;
          if (names.some((n) => n.startsWith(qNorm))) return 1;
          return 0;
        };
        const rankDiff = bestRank(b) - bestRank(a);
        if (rankDiff !== 0) return rankDiff;
        if (Boolean(a.isGroup) !== Boolean(b.isGroup)) return a.isGroup ? 1 : -1;
      }
      const tsDiff = (b.lastMessageTs || 0) - (a.lastMessageTs || 0);
      if (tsDiff !== 0) return tsDiff;
      if (Boolean(a.isGroup) !== Boolean(b.isGroup)) return a.isGroup ? 1 : -1;
      return (a.name || '').localeCompare(b.name || '');
    })
    .slice(0, Math.min(Math.max(Number(limit) || 20, 1), 100))
    .map(({ _aliases, ...pub }) => pub);
  return items;
}

export function listContacts(session, search = '', limit = 50) {
  const qNorm = normalizeSearchText(search);
  const digits = normalizePhone(search);
  return buildMergedDirectory(session)
    .filter((c) => !c.isGroup)
    .filter((c) => {
      if (!qNorm) return true;
      const names = [c.name, ...(c._aliases || [])].filter(Boolean);
      if (names.some((n) => normalizeSearchText(n).includes(qNorm))) return true;
      if (digits && (c.phone || '').includes(digits)) return true;
      return false;
    })
    .sort((a, b) => {
      if (qNorm) {
        const aPrefix = [a.name, ...(a._aliases || [])]
          .some((n) => normalizeSearchText(n).startsWith(qNorm))
          ? 1
          : 0;
        const bPrefix = [b.name, ...(b._aliases || [])]
          .some((n) => normalizeSearchText(n).startsWith(qNorm))
          ? 1
          : 0;
        if (aPrefix !== bPrefix) return bPrefix - aPrefix;
      }
      const tsDiff = (b.lastMessageTs || 0) - (a.lastMessageTs || 0);
      if (tsDiff !== 0) return tsDiff;
      return (a.name || '').localeCompare(b.name || '');
    })
    .slice(0, Math.min(Math.max(Number(limit) || 50, 1), 150))
    .map(({ _aliases, ...pub }) => pub);
}

export async function resolveTarget(session, target) {
  const raw = String(target || '').trim();
  if (!raw) {
    throw new Error('Destinatario vacío');
  }

  if (raw.includes('@')) {
    const chat = session.chats.get(raw);
    return {
      jid: raw,
      label: chat?.name || session.displayNameFor(raw),
    };
  }

  const qNorm = normalizeSearchText(raw);
  const digits = normalizePhone(raw);

  // If user explicitly provided a phone number (7+ digits, mostly numeric)
  const strippedRaw = raw.replace(/[\s+()-]/g, '');
  if (digits.length >= 7 && /^\d+$/.test(strippedRaw)) {
    const dirMatch = buildMergedDirectory(session).find((d) => !d.isGroup && d.phone === digits);
    if (session.sock && session.status === 'connected') {
      try {
        const check = await session.sock.onWhatsApp(digits);
        if (Array.isArray(check) && check[0]?.exists && check[0]?.jid) {
          const jid = check[0].jid;
          return { jid, label: dirMatch?.name || session.displayNameFor(jid, `+${digits}`) };
        }
        // Argentina convenience fallback (+54 -> +549) if not found directly
        if (digits.startsWith('54') && !digits.startsWith('549')) {
          const arCheck = await session.sock.onWhatsApp(`549${digits.slice(2)}`);
          if (Array.isArray(arCheck) && arCheck[0]?.exists && arCheck[0]?.jid) {
            const jid = arCheck[0].jid;
            return { jid, label: dirMatch?.name || session.displayNameFor(jid, `+${digits}`) };
          }
        }
      } catch {
        // fallback to standard JID
      }
    }
    const fallbackJid = dirMatch?.jid || `${digits}@s.whatsapp.net`;
    return { jid: fallbackJid, label: dirMatch?.name || session.displayNameFor(fallbackJid, `+${digits}`) };
  }

  // Search by accent-insensitive name across merged chats and contacts
  const matches = [];
  for (const entry of buildMergedDirectory(session)) {
    const allNormNames = [entry.name, ...(entry._aliases || [])]
      .map(normalizeSearchText)
      .filter(Boolean);
    const matchingNames = allNormNames.filter((n) => n.includes(qNorm));
    if (matchingNames.length === 0) continue;
    matches.push({
      jid: entry.jid,
      name: entry.name || entry.phone || entry.jid,
      phone: entry.phone || normalizePhone(entry.jid),
      isGroup: Boolean(entry.isGroup),
      exact: matchingNames.some((n) => n === qNorm),
      prefix: matchingNames.some((n) => n.startsWith(qNorm)),
      ts: entry.lastMessageTs || 0,
    });
  }

  matches.sort((a, b) => {
    if (a.exact !== b.exact) return a.exact ? -1 : 1;
    if (a.prefix !== b.prefix) return a.prefix ? -1 : 1;
    if (a.isGroup !== b.isGroup) return a.isGroup ? 1 : -1;
    return b.ts - a.ts;
  });

  if (matches.length === 0) {
    throw new Error(
      `No encontré ningún contacto o chat que coincida con '${raw}'. Podés pasarme el número con código de país (o guardarlo como contacto/alias) para ubicarlo al instante.`
    );
  }
  const exactMatches = matches.filter((m) => m.exact);
  if (exactMatches.length === 1) {
    return { jid: exactMatches[0].jid, label: exactMatches[0].name };
  }
  if (matches.length > 1) {
    const err = new Error(`Hay múltiples contactos que coinciden con '${raw}'`);
    err.code = 'AMBIGUOUS_RECIPIENT';
    err.candidates = matches.slice(0, 5).map((m) => ({
      jid: m.jid,
      name: m.name,
      phone: m.phone || normalizePhone(m.jid),
    }));
    throw err;
  }

  return { jid: matches[0].jid, label: matches[0].name };
}

