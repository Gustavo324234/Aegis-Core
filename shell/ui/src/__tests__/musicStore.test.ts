import { beforeEach, describe, expect, it } from 'vitest';
import { useMusicStore, type MusicTrack } from '../store/musicStore';

const trackA: MusicTrack = {
    videoId: 'id-a',
    title: 'Song A',
    channel: 'Artist A',
    thumbnail: '',
    provider: 'spotify',
};

const trackB: MusicTrack = {
    videoId: 'id-b',
    title: 'Song B',
    channel: 'Artist B',
    thumbnail: '',
    provider: 'spotify',
};

const trackC: MusicTrack = {
    videoId: 'id-c',
    title: 'Song C',
    channel: 'Artist C',
    thumbnail: '',
    provider: 'youtube',
};

describe('musicStore', () => {
    beforeEach(() => {
        useMusicStore.getState().closePlayer();
        useMusicStore.setState({ shuffle: true, repeatMode: 'off', replayNonce: 0 });
    });

    it('defaults to shuffle=true and requests related tracks when single track ends', () => {
        useMusicStore.getState().playTrack(trackA);
        expect(useMusicStore.getState().shuffle).toBe(true);
        expect(useMusicStore.getState().repeatMode).toBe('off');

        const res = useMusicStore.getState().handleTrackEnded();
        expect(res).toBe('need_related');
    });

    it('picks unplayed tracks in shuffle mode and cycles repeat modes', () => {
        useMusicStore.getState().playTrack(trackA);
        useMusicStore.getState().appendQueue([trackB, trackC]);

        const r1 = useMusicStore.getState().handleTrackEnded();
        expect(r1).toBe('switched');
        const firstNext = useMusicStore.getState().currentTrack?.videoId;
        expect(['id-b', 'id-c']).toContain(firstNext);

        const r2 = useMusicStore.getState().handleTrackEnded();
        expect(r2).toBe('switched');
        const secondNext = useMusicStore.getState().currentTrack?.videoId;
        expect(['id-b', 'id-c']).toContain(secondNext);
        expect(secondNext).not.toBe(firstNext);

        // Now all 3 played: with repeatMode='off' it asks for related tracks
        expect(useMusicStore.getState().handleTrackEnded()).toBe('need_related');
    });

    it('supports disabling shuffle, sequential playback, repeat=all, and repeat=one', () => {
        useMusicStore.getState().toggleShuffle();
        expect(useMusicStore.getState().shuffle).toBe(false);

        useMusicStore.getState().playTrack(trackA);
        useMusicStore.getState().appendQueue([trackB]);

        // Sequential advance
        expect(useMusicStore.getState().handleTrackEnded()).toBe('switched');
        expect(useMusicStore.getState().currentTrack?.videoId).toBe('id-b');

        // At end with repeat=off -> stops
        expect(useMusicStore.getState().handleTrackEnded()).toBe('stopped');
        expect(useMusicStore.getState().isPlaying).toBe(false);

        // Cycle to repeat=all -> wraps back to trackA
        useMusicStore.getState().cycleRepeatMode();
        expect(useMusicStore.getState().repeatMode).toBe('all');
        expect(useMusicStore.getState().handleTrackEnded()).toBe('switched');
        expect(useMusicStore.getState().currentTrack?.videoId).toBe('id-a');

        // Cycle to repeat=one -> replays same track via replayNonce
        useMusicStore.getState().cycleRepeatMode();
        expect(useMusicStore.getState().repeatMode).toBe('one');
        const prevNonce = useMusicStore.getState().replayNonce;
        expect(useMusicStore.getState().handleTrackEnded()).toBe('replay');
        expect(useMusicStore.getState().replayNonce).toBe(prevNonce + 1);
    });

    it('supports prevTrack back through playback history', () => {
        useMusicStore.getState().toggleShuffle();
        useMusicStore.getState().playTrack(trackA);
        useMusicStore.getState().appendQueue([trackB]);
        useMusicStore.getState().nextTrack();
        expect(useMusicStore.getState().currentTrack?.videoId).toBe('id-b');

        expect(useMusicStore.getState().prevTrack()).toBe('switched');
        expect(useMusicStore.getState().currentTrack?.videoId).toBe('id-a');
    });
});
