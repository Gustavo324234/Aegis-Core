import fs from 'node:fs/promises';
import { BASE_DATA_DIR, PORT, HOST, SECRET } from './lib/config.mjs';
import { ensurePrivateDir, sanitizeTenant } from './lib/utils.mjs';
import { loadWhatsAppDeps } from './lib/deps.mjs';
import { sessions, getSession } from './lib/session.mjs';
import { server } from './lib/server.mjs';

async function autoWarmSavedTenants() {
  try {
    await ensurePrivateDir(BASE_DATA_DIR);
    const entries = await fs.readdir(BASE_DATA_DIR, { withFileTypes: true });
    for (const ent of entries) {
      if (!ent.isDirectory()) continue;
      try {
        const tenantId = sanitizeTenant(ent.name);
        const session = getSession(tenantId);
        if (await session.hasSavedCreds()) {
          session.connect().catch(() => {});
        }
      } catch {}
    }
  } catch {}
}

server.listen(PORT, HOST, () => {
  if (!SECRET) {
    console.error(
      '[SECURITY] WA_BRIDGE_SECRET is not configured; all authenticated WhatsApp bridge endpoints will fail closed with 401.'
    );
  }
  console.log(`Aegis WhatsApp Bridge listening on http://${HOST}:${PORT}`);
  loadWhatsAppDeps().catch(() => {});
  autoWarmSavedTenants();
});

async function shutdown() {
  for (const s of sessions.values()) {
    await s.disconnect(false).catch(() => {});
  }
  server.close(() => process.exit(0));
  setTimeout(() => process.exit(0), 2000);
}

process.on('unhandledRejection', (reason) => {
  console.error('[WhatsAppBridge] Unhandled promise rejection (kept alive):', reason);
});
process.on('uncaughtException', (err) => {
  console.error('[WhatsAppBridge] Uncaught exception (kept alive):', err);
});

process.on('SIGINT', shutdown);
process.on('SIGTERM', shutdown);
