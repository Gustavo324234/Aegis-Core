import test from 'node:test';
import assert from 'node:assert/strict';
import {
  assertSafeServerUrl,
  extractQrTenant,
  extractTenantFromUrlPath,
  isLoopbackHost,
  isPrivateLanHost,
  stripSecretsFromScannedUrl,
} from '../src/services/urlPolicy.ts';

test('urlPolicy: classifies loopback and RFC1918 hosts accurately', () => {
  assert.equal(isLoopbackHost('127.0.0.1'), true);
  assert.equal(isLoopbackHost('localhost'), true);
  assert.equal(isLoopbackHost('::1'), true);
  assert.equal(isLoopbackHost('192.168.1.10'), false);

  assert.equal(isPrivateLanHost('192.168.1.25'), true);
  assert.equal(isPrivateLanHost('10.0.0.5'), true);
  assert.equal(isPrivateLanHost('172.16.4.2'), true);
  assert.equal(isPrivateLanHost('172.32.0.1'), false);
  assert.equal(isPrivateLanHost('aegis.local'), true);
  assert.equal(isPrivateLanHost('connect.orioncrea.com'), false);
});

test('urlPolicy: enforces HTTPS on public hosts and allows LAN HTTP fallback', () => {
  assert.equal(
    assertSafeServerUrl('http://connect.example.com/u/tavo', true),
    'https://connect.example.com/u/tavo',
  );
  assert.throws(() => assertSafeServerUrl('http://connect.example.com/u/tavo', false));
  assert.throws(() => assertSafeServerUrl('http://127.0.0.1:8090', true));
  assert.equal(
    assertSafeServerUrl('http://192.168.1.40:8090/', false),
    'http://192.168.1.40:8090',
  );
});

test('urlPolicy: extracts tenant slug and strips setup secrets from scanned QR URLs', () => {
  const raw = new URL('https://relay.example.com/u/Tavo%20Dev?setup_token=secret123&lang=es#frag');
  assert.equal(extractTenantFromUrlPath(raw.toString()), 'Tavo Dev');
  const clean = stripSecretsFromScannedUrl(raw);
  assert.equal(clean, 'https://relay.example.com/u/Tavo%20Dev?lang=es');
  assert.equal(clean.includes('secret123'), false);
});

test('urlPolicy: node_id QR keeps serverUrl clean and extracts local tenant from query', () => {
  const raw = new URL(
    'https://connect.orioncrea.com/u/nd_aaa?tenant=tavo&setup_token=secret123#frag',
  );
  assert.equal(extractTenantFromUrlPath(raw.toString()), 'nd_aaa');
  assert.equal(extractQrTenant(raw.toString()), 'tavo');
  const clean = stripSecretsFromScannedUrl(raw);
  assert.equal(clean, 'https://connect.orioncrea.com/u/nd_aaa');

  // Legacy QR without ?tenant= still falls back to the path slug.
  assert.equal(
    extractQrTenant('https://connect.orioncrea.com/u/Tavo%20Dev'),
    'Tavo Dev',
  );
});

test('offline FIFO queue ordering and cursor deduplication contract', () => {
  const queue = [
    { mutation_id: 'm1', created_at: 100 },
    { mutation_id: 'm2', created_at: 200 },
    { mutation_id: 'm3', created_at: 300 },
  ];
  const ordered = [...queue].sort((a, b) => a.created_at - b.created_at).map((x) => x.mutation_id);
  assert.deepEqual(ordered, ['m1', 'm2', 'm3']);

  const existing = [{ id: 'srv-1000-user', role: 'user', content: 'hola', timestamp: 1000 }];
  const incoming = [
    { role: 'user', content: 'hola', timestamp_ms: 1000 },
    { role: 'assistant', content: 'hola!', timestamp_ms: 1500 },
  ];
  const merged = [...existing];
  for (const item of incoming) {
    const id = `srv-${item.timestamp_ms}-${item.role}`;
    if (!merged.some((m) => m.id === id)) {
      merged.push({ id, role: item.role, content: item.content, timestamp: item.timestamp_ms });
    }
  }
  assert.equal(merged.length, 2);
});
