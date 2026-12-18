import http from 'node:http';
import { PORT, HOST } from './config.mjs';
import { sanitizeTenant, constantTimeBearerCheck } from './utils.mjs';
import { getSession } from './session.mjs';

export async function readJsonBody(req) {
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > 1024 * 1024) {
      throw new Error('Payload too large');
    }
    chunks.push(chunk);
  }
  const raw = Buffer.concat(chunks).toString('utf8').trim();
  return raw ? JSON.parse(raw) : {};
}

export function sendJson(res, statusCode, data) {
  const body = JSON.stringify(data);
  res.writeHead(statusCode, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
  });
  res.end(body);
}

export const server = http.createServer(async (req, res) => {
  try {
    const parsedUrl = new URL(req.url || '/', `http://${HOST}:${PORT}`);
    const pathname = parsedUrl.pathname;

    if (req.method === 'GET' && pathname === '/health') {
      return sendJson(res, 200, { ok: true, service: 'aegis-whatsapp-bridge' });
    }

    if (!constantTimeBearerCheck(req.headers.authorization)) {
      return sendJson(res, 401, { error: 'unauthorized' });
    }

    if (req.method === 'GET' && pathname === '/status') {
      const tenantId = sanitizeTenant(parsedUrl.searchParams.get('tenant'));
      const session = getSession(tenantId);
      await session.ensureLoaded();
      return sendJson(res, 200, session.getStatusSnapshot());
    }

    if (req.method === 'POST' && pathname === '/connect') {
      const body = await readJsonBody(req);
      const tenantId = sanitizeTenant(body.tenant || parsedUrl.searchParams.get('tenant'));
      const session = getSession(tenantId);
      const snapshot = await session.connect();
      return sendJson(res, 200, snapshot);
    }

    if (req.method === 'POST' && pathname === '/disconnect') {
      const body = await readJsonBody(req);
      const tenantId = sanitizeTenant(body.tenant || parsedUrl.searchParams.get('tenant'));
      const logout = Boolean(body.logout);
      const session = getSession(tenantId);
      const snapshot = await session.disconnect(logout);
      return sendJson(res, 200, snapshot);
    }

    if (req.method === 'GET' && pathname === '/chats') {
      const tenantId = sanitizeTenant(parsedUrl.searchParams.get('tenant'));
      const search = parsedUrl.searchParams.get('search') || '';
      const limit = Number(parsedUrl.searchParams.get('limit') || 20);
      const session = getSession(tenantId);
      await session.ensureLoaded();
      const chats = session.listChats(search, limit);
      return sendJson(res, 200, {
        status: session.status,
        connected: session.status === 'connected',
        count: chats.length,
        total_chats: session.chats.size,
        total_contacts: session.contacts.size,
        chats,
      });
    }

    if (req.method === 'GET' && pathname === '/contacts') {
      const tenantId = sanitizeTenant(parsedUrl.searchParams.get('tenant'));
      const search = parsedUrl.searchParams.get('search') || '';
      const limit = Number(parsedUrl.searchParams.get('limit') || 50);
      const session = getSession(tenantId);
      await session.ensureLoaded();
      const contacts = session.listContacts(search, limit);
      return sendJson(res, 200, {
        status: session.status,
        connected: session.status === 'connected',
        count: contacts.length,
        total_contacts: session.contacts.size,
        contacts,
      });
    }

    if (req.method === 'GET' && pathname === '/messages') {
      const tenantId = sanitizeTenant(parsedUrl.searchParams.get('tenant'));
      const chat = parsedUrl.searchParams.get('chat') || '';
      const limit = Number(parsedUrl.searchParams.get('limit') || 20);
      const session = getSession(tenantId);
      await session.ensureLoaded();
      const data = await session.readMessages(chat, limit);
      return sendJson(res, 200, {
        status: session.status,
        connected: session.status === 'connected',
        ...data,
      });
    }

    if (req.method === 'POST' && pathname === '/resolve') {
      const body = await readJsonBody(req);
      const tenantId = sanitizeTenant(body.tenant || parsedUrl.searchParams.get('tenant'));
      const session = getSession(tenantId);
      await session.ensureLoaded();
      const resolved = await session.resolveTarget(body.to || body.target || '');
      return sendJson(res, 200, resolved);
    }

    if (req.method === 'POST' && pathname === '/send') {
      const body = await readJsonBody(req);
      const tenantId = sanitizeTenant(body.tenant || parsedUrl.searchParams.get('tenant'));
      const session = getSession(tenantId);
      const result = await session.sendMessage(body.to, body.text);
      return sendJson(res, 200, result);
    }

    return sendJson(res, 404, { error: 'not_found' });
  } catch (err) {
    const status = err?.code === 'AMBIGUOUS_RECIPIENT' ? 409 : 400;
    return sendJson(res, status, {
      error: err?.code || 'bridge_error',
      message: err?.message || String(err),
      candidates: err?.candidates || undefined,
    });
  }
});
