import { create } from 'zustand';

export type RepeatMode = 'off' | 'all' | 'one';
export type AdvanceResult = 'replay' | 'switched' | 'need_related' | 'stopped';

export interface MusicTrack {
    videoId: string;
    title: string;
    channel: string;
    thumbnail: string;
    provider: string;
}

interface MusicState {
    currentTrack: MusicTrack | null;
    queue: MusicTrack[];
    currentIndex: number;
    playedIndices: number[];
    shuffle: boolean;
    repeatMode: RepeatMode;
    replayNonce: number;
    isPlaying: boolean;
    volume: number;
    isPlayerVisible: boolean;
    playerReady: boolean;
    playTrack: (track: MusicTrack) => void;
    appendQueue: (tracks: MusicTrack[]) => void;
    toggleShuffle: () => void;
    cycleRepeatMode: () => void;
    nextTrack: (fromEnded?: boolean) => AdvanceResult;
    prevTrack: () => AdvanceResult;
    handleTrackEnded: () => AdvanceResult;
    setPlaying: (playing: boolean) => void;
    setVolume: (vol: number) => void;
    setPlayerReady: (ready: boolean) => void;
    closePlayer: () => void;
}

export const useMusicStore = create<MusicState>((set, get) => ({
    currentTrack: null,
    queue: [],
    currentIndex: -1,
    playedIndices: [],
    shuffle: true,
    repeatMode: 'off',
    replayNonce: 0,
    isPlaying: false,
    volume: 70,
    isPlayerVisible: false,
    playerReady: false,

    playTrack: (track) => {
        const { queue } = get();
        const existingIdx = queue.findIndex(
            (t) => t.videoId === track.videoId && t.provider === track.provider,
        );
        const nextQueue = existingIdx >= 0 ? queue : [...queue, track];
        const nextIndex = existingIdx >= 0 ? existingIdx : nextQueue.length - 1;
        set({
            queue: nextQueue,
            currentIndex: nextIndex,
            playedIndices: [nextIndex],
            currentTrack: nextQueue[nextIndex],
            isPlaying: true,
            isPlayerVisible: true,
            playerReady: false,
        });
    },

    appendQueue: (tracks) => {
        if (!tracks.length) return;
        const { queue } = get();
        const seen = new Set(queue.map((t) => `${t.provider}:${t.videoId}`));
        const fresh = tracks.filter((t) => {
            const key = `${t.provider}:${t.videoId}`;
            if (seen.has(key)) return false;
            seen.add(key);
            return true;
        });
        if (fresh.length > 0) {
            set({ queue: [...queue, ...fresh] });
        }
    },

    toggleShuffle: () => set((s) => ({ shuffle: !s.shuffle })),

    cycleRepeatMode: () =>
        set((s) => ({
            repeatMode: s.repeatMode === 'off' ? 'all' : s.repeatMode === 'all' ? 'one' : 'off',
        })),

    nextTrack: (fromEnded = false) => {
        const { queue, currentIndex, playedIndices, shuffle, repeatMode, replayNonce } = get();
        if (queue.length === 0) return 'stopped';

        if (shuffle) {
            const playedSet = new Set(playedIndices);
            const unplayed = queue
                .map((_, i) => i)
                .filter((i) => i !== currentIndex && !playedSet.has(i));

            if (unplayed.length > 0) {
                const chosen = unplayed[Math.floor(Math.random() * unplayed.length)];
                set({
                    currentIndex: chosen,
                    currentTrack: queue[chosen],
                    playedIndices: [...playedIndices, chosen],
                    isPlaying: true,
                    playerReady: false,
                });
                return 'switched';
            }

            if (repeatMode === 'all') {
                if (queue.length === 1) {
                    set({ replayNonce: replayNonce + 1, isPlaying: true });
                    return 'replay';
                }
                const candidates = queue.map((_, i) => i).filter((i) => i !== currentIndex);
                const chosen = candidates[Math.floor(Math.random() * candidates.length)];
                set({
                    currentIndex: chosen,
                    currentTrack: queue[chosen],
                    playedIndices: [chosen],
                    isPlaying: true,
                    playerReady: false,
                });
                return 'switched';
            }

            return 'need_related';
        }

        if (currentIndex + 1 < queue.length) {
            const nextIdx = currentIndex + 1;
            set({
                currentIndex: nextIdx,
                currentTrack: queue[nextIdx],
                playedIndices: [...playedIndices, nextIdx],
                isPlaying: true,
                playerReady: false,
            });
            return 'switched';
        }

        if (repeatMode === 'all') {
            if (queue.length === 1) {
                set({ replayNonce: replayNonce + 1, isPlaying: true });
                return 'replay';
            }
            set({
                currentIndex: 0,
                currentTrack: queue[0],
                playedIndices: [0],
                isPlaying: true,
                playerReady: false,
            });
            return 'switched';
        }

        if (fromEnded) {
            set({ isPlaying: false });
            return 'stopped';
        }

        return 'need_related';
    },

    prevTrack: () => {
        const { queue, currentIndex, playedIndices, replayNonce } = get();
        if (queue.length === 0) return 'stopped';

        if (playedIndices.length > 1) {
            const nextHistory = playedIndices.slice(0, -1);
            const prevIdx = nextHistory[nextHistory.length - 1];
            set({
                currentIndex: prevIdx,
                currentTrack: queue[prevIdx],
                playedIndices: nextHistory,
                isPlaying: true,
                playerReady: false,
            });
            return 'switched';
        }

        if (currentIndex > 0) {
            const prevIdx = currentIndex - 1;
            set({
                currentIndex: prevIdx,
                currentTrack: queue[prevIdx],
                playedIndices: [prevIdx],
                isPlaying: true,
                playerReady: false,
            });
            return 'switched';
        }

        set({ replayNonce: replayNonce + 1, isPlaying: true });
        return 'replay';
    },

    handleTrackEnded: () => {
        const { repeatMode, replayNonce, nextTrack } = get();
        if (repeatMode === 'one') {
            set({ replayNonce: replayNonce + 1, isPlaying: true });
            return 'replay';
        }
        return nextTrack(true);
    },

    setPlaying: (isPlaying) => set({ isPlaying }),
    setVolume: (volume) => set({ volume }),
    setPlayerReady: (playerReady) => set({ playerReady }),
    closePlayer: () =>
        set({
            isPlayerVisible: false,
            isPlaying: false,
            currentTrack: null,
            queue: [],
            currentIndex: -1,
            playedIndices: [],
        }),
}));
