import test from 'node:test';
import assert from 'node:assert/strict';
import {
  detectPersonaTone,
  isFarewellUtterance,
  pickWakeFarewell,
  pickWakeGreeting,
} from '../src/audio/wakePhrases.ts';
import { parseMusicTagsFromText, useMusicStore } from '../src/stores/musicStore.ts';

test('wakePhrases: detects persona tone from prompt', () => {
  assert.equal(detectPersonaTone('Sos un asistente cordial y respetuoso.'), 'cordial');
  assert.equal(detectPersonaTone('Respondé directo y sin rodeos.'), 'direct');
  assert.equal(detectPersonaTone('Hablá con calidez y cercanía.'), 'warm');
});

test('wakePhrases: generates non-repeating greetings and farewells by gender/tone', () => {
  const g1 = pickWakeGreeting('male', 'cordial');
  const g2 = pickWakeGreeting('male', 'cordial');
  assert.ok(g1.toLowerCase().includes('señor'));
  assert.notEqual(g1, g2);

  const f1 = pickWakeFarewell('female', 'cordial');
  const f2 = pickWakeFarewell('female', 'cordial');
  assert.ok(f1.toLowerCase().includes('señora'));
  assert.notEqual(f1, f2);
});

test('wakePhrases: detects pure farewell utterances without intercepting real commands', () => {
  assert.equal(isFarewellUtterance('muchas gracias'), true);
  assert.equal(isFarewellUtterance('Gracias Aegis!'), true);
  assert.equal(isFarewellUtterance('eso es todo, chau'), false);
  assert.equal(isFarewellUtterance('eso es todo'), true);
  assert.equal(isFarewellUtterance('gracias, ahora poné música'), false);
  assert.equal(isFarewellUtterance('qué hora es'), false);
});

test('musicStore: shuffle default, repeat cycle, queue deduplication, and tag parsing', () => {
  useMusicStore.getState().closePlayer();
  assert.equal(useMusicStore.getState().shuffle, true);
  assert.equal(useMusicStore.getState().repeatMode, 'off');

  useMusicStore.getState().playTrack({
    videoId: 'abc12345',
    title: 'Track 1',
    channel: 'Artist 1',
    thumbnail: '',
    provider: 'spotify',
  });
  assert.equal(useMusicStore.getState().isPlayerVisible, true);
  assert.equal(useMusicStore.getState().isPlaying, true);

  useMusicStore.getState().appendQueue([
    { videoId: 'abc12345', title: 'Dup', channel: 'Artist 1', thumbnail: '', provider: 'spotify' },
    { videoId: 'def67890', title: 'Track 2', channel: 'Artist 2', thumbnail: '', provider: 'spotify' },
  ]);
  assert.equal(useMusicStore.getState().queue.length, 2);

  assert.equal(useMusicStore.getState().nextTrack(), 'switched');
  assert.equal(useMusicStore.getState().nextTrack(), 'need_related');

  useMusicStore.getState().cycleRepeatMode();
  assert.equal(useMusicStore.getState().repeatMode, 'all');
  useMusicStore.getState().cycleRepeatMode();
  assert.equal(useMusicStore.getState().repeatMode, 'one');
  assert.equal(useMusicStore.getState().handleTrackEnded(), 'replay');
  useMusicStore.getState().cycleRepeatMode();
  assert.equal(useMusicStore.getState().repeatMode, 'off');

  const parsedPlay = parseMusicTagsFromText('Reproduciendo Soda Stereo [MUSIC_PLAY:spotify:4uLU6hMCjMI75M1A2tKUQC]');
  assert.equal(parsedPlay.cleanedText, 'Reproduciendo Soda Stereo');
  assert.deepEqual(parsedPlay.play, {
    provider: 'spotify',
    trackId: '4uLU6hMCjMI75M1A2tKUQC',
    title: 'Reproduciendo Soda Stereo',
  });

  const parsedVol = parseMusicTagsFromText('Volumen al 85% [MUSIC_VOLUME:85]');
  assert.equal(parsedVol.cleanedText, 'Volumen al 85%');
  assert.deepEqual(parsedVol.control, { action: 'volume', volume: 85 });
});
