import test from 'node:test';
import assert from 'node:assert/strict';
import {
  cachedMessageFromDelta,
  sortCachedMessagesByTimestamp,
} from '../src/services/offlineConversation.ts';
import { extractQrTenant, stripSecretsFromScannedUrl } from '../src/services/urlPolicy.ts';

test('critical flow: login keeps relay node_id URL clean and recovers tenant', () => {
  const serverUrl = 'https://connect.orioncrea.com/u/nd_aaa?tenant=tavo&setup_token=secret';
  assert.equal(stripSecretsFromScannedUrl(serverUrl), 'https://connect.orioncrea.com/u/nd_aaa');
  assert.equal(extractQrTenant(serverUrl), 'tavo');
});

test('critical flow: offline conversation delta maps and sorts messages', () => {
  const mapped = cachedMessageFromDelta({
    role: 'assistant',
    content: 'hola',
    timestamp: '2026-12-18T10:00:00.000Z',
    timestamp_ms: 2000,
  });
  assert.equal(mapped.id, 'srv-2000-assistant');
  assert.equal(mapped.role, 'assistant');
  assert.equal(mapped.timestamp, 2000);
  assert.equal(mapped.syncStatus, 'synced');

  const sorted = sortCachedMessagesByTimestamp([
    { id: 'b', timestamp: 3000 },
    { id: 'a', timestamp: 1000 },
    { id: 'c', timestamp: 2000 },
  ]);
  assert.deepEqual(
    sorted.map((item) => item.id),
    ['a', 'c', 'b'],
  );
});