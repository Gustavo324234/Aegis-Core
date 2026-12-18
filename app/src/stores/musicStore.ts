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

export interface ParsedMusicTagResult {
  cleanedText: string;
  play?: {
    provider: 'spotify' | 'youtube';
    trackId: string;
    title: string;
  };
  control?: {
    action: 'pause' | 'resume' | 'stop' | 'volume';
    volume?: number;
  };
}

/**
 * Extracts `[MUSIC_PLAY:*]` and `[MUSIC_PAUSE|RESUME|STOP|VOLUME:*]` tags
 * emitted by the kernel `play_music` tool and returns the cleaned assistant text.
 */
export function parseMusicTagsFromText(text: string): ParsedMusicTagResult {
  const playMatch = text.match(/\[MUSIC_PLAY:(spotify|youtube):([A-Za-z0-9_:%-]{5,50})\]/);
  const ctrlMatch = text.match(/\[(MUSIC_PAUSE|MUSIC_RESUME|MUSIC_STOP|MUSIC_VOLUME:(\d{1,3}))\]/);

  if (!playMatch && !ctrlMatch) {
    return { cleanedText: text };
  }

  const cleanedText = text
    .replace(/\s*\[MUSIC_PLAY:(spotify|youtube):([A-Za-z0-9_:%-]{5,50})\]/g, '')
    .replace(/\s*\[(MUSIC_PAUSE|MUSIC_RESUME|MUSIC_STOP|MUSIC_VOLUME:\d{1,3})\]/g, '')
    .trim();

  if (playMatch) {
    const provider = playMatch[1] as 'spotify' | 'youtube';
    const trackId = playMatch[2];
    const title = cleanedText.split('\n')[0]?.slice(0, 80) || 'Reproduciendo';
    return {
      cleanedText,
      play: { provider, trackId, title },
    };
  }

  if (ctrlMatch) {
    const tag = ctrlMatch[1];
    if (tag === 'MUSIC_PAUSE') return { cleanedText, control: { action: 'pause' } };
    if (tag === 'MUSIC_RESUME') return { cleanedText, control: { action: 'resume' } };
    if (tag === 'MUSIC_STOP') return { cleanedText, control: { action: 'stop' } };
    if (ctrlMatch[2]) {
      return {
        cleanedText,
        control: {
          action: 'volume',
          volume: Math.max(0, Math.min(100, Number(ctrlMatch[2]))),
        },
      };
    }
  }

  return { cleanedText };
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
