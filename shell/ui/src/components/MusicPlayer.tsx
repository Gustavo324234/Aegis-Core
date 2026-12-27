import React, { useEffect, useRef, useState } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Play, Pause, Volume2, VolumeX, X, Music2, ChevronDown, Shuffle, Repeat, Repeat1, SkipBack, SkipForward } from 'lucide-react';
import { useMusicStore } from '../store/musicStore';
import { useAegisStore } from '../store/useAegisStore';
import { getApiBase } from './connected_accounts/types';

interface SpotifyPlaybackState {
    paused?: boolean;
    position?: number;
    duration?: number;
    track_window?: {
        current_track?: {
            name?: string;
            artists?: { name?: string }[];
            album?: { images?: { url?: string }[] };
        };
    };
}

interface SpotifyPlayerInstance {
    connect: () => Promise<boolean>;
    disconnect: () => void;
    addListener: <T>(event: string, cb: (payload: T) => void) => void;
    getCurrentState?: () => Promise<SpotifyPlaybackState | null>;
    pause: () => Promise<void>;
    resume: () => Promise<void>;
    seek: (positionMs: number) => Promise<void>;
    setVolume: (vol: number) => Promise<void>;
    activateElement?: () => Promise<void>;
}

declare global {
    interface Window {
        YT: {
            Player: new (elementId: string, config: object) => YouTubePlayer;
            PlayerState: { PLAYING: number; PAUSED: number; ENDED: number };
        };
        onYouTubeIframeAPIReady: () => void;
        Spotify?: {
            Player: new (config: {
                name: string;
                getOAuthToken: (cb: (token: string) => void) => void;
                volume?: number;
            }) => SpotifyPlayerInstance;
        };
        onSpotifyWebPlaybackSDKReady?: () => void;
    }
}

interface YouTubePlayer {
    playVideo: () => void;
    pauseVideo: () => void;
    seekTo: (seconds: number, allowSeekAhead?: boolean) => void;
    getCurrentTime?: () => number;
    getDuration?: () => number;
    setVolume: (vol: number) => void;
    getVolume: () => number;
    getVideoData: () => { title: string; author: string };
    destroy: () => void;
}

const formatTime = (ms: number): string => {
    const totalSec = Math.max(0, Math.floor(ms / 1000));
    const min = Math.floor(totalSec / 60);
    const sec = totalSec % 60;
    return `${min}:${sec.toString().padStart(2, '0')}`;
};

const MusicPlayer: React.FC = () => {
    const {
        currentTrack, isPlaying, volume, isPlayerVisible, playerReady,
        shuffle, repeatMode, replayNonce,
        setPlaying, setVolume, setPlayerReady, closePlayer,
        toggleShuffle, cycleRepeatMode, nextTrack, prevTrack,
    } = useMusicStore();

    const playerRef = useRef<YouTubePlayer | null>(null);
    const spotifyPlayerRef = useRef<SpotifyPlayerInstance | null>(null);
    const spotifyDeviceIdRef = useRef<string | null>(null);
    const spotifyWasPlayingRef = useRef(false);
    const spotifyEndedLockRef = useRef(false);
    const needsPlayActivationRef = useRef(false);
    const [isMinimized, setIsMinimized] = useState(false);
    const prevVolumeRef = useRef(volume > 0 ? volume : 80);
    const [resolvedTitle, setResolvedTitle] = useState('');
    const [spotifyThumb, setSpotifyThumb] = useState('');
    const [spotifySdkFailed, setSpotifySdkFailed] = useState(false);
    const [positionMs, setPositionMs] = useState(0);
    const [durationMs, setDurationMs] = useState(0);

    const fallbackManualAdvance = () => {
        const { queue, currentIndex, shuffle } = useMusicStore.getState();
        if (queue.length > 1) {
            const candidates = queue.map((_, i) => i).filter((i) => i !== currentIndex);
            const chosen = shuffle
                ? candidates[Math.floor(Math.random() * candidates.length)]
                : (currentIndex + 1) % queue.length;
            useMusicStore.setState({
                currentIndex: chosen,
                currentTrack: queue[chosen],
                playedIndices: [chosen],
                isPlaying: true,
                playerReady: false,
            });
        }
        // If only 1 track is in the queue, keep it playing instead of pausing.
    };

    const fetchRelatedAndAdvance = async (fromEnded = false) => {
        const { currentTrack: active, queue, appendQueue, nextTrack: advance, setPlaying: setPlay } =
            useMusicStore.getState();
        const { tenantId, sessionKey } = useAegisStore.getState();
        const handleUnavailable = () => {
            if (fromEnded) setPlay(false);
            else fallbackManualAdvance();
        };
        if (!active || !tenantId || !sessionKey) {
            handleUnavailable();
            return;
        }
        const seedQuery = (resolvedTitle || active.title || active.channel || '').trim();
        if (!seedQuery) {
            handleUnavailable();
            return;
        }
        try {
            const res = await fetch(`${getApiBase()}/api/music/related`, {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    provider: active.provider,
                    query: seedQuery,
                    exclude_ids: queue.map((t) => t.videoId),
                }),
            });
            if (!res.ok) {
                handleUnavailable();
                return;
            }
            const data = await res.json();
            const tracks = Array.isArray(data?.tracks) ? data.tracks : [];
            if (tracks.length > 0) {
                appendQueue(tracks);
                advance();
            } else {
                handleUnavailable();
            }
        } catch {
            handleUnavailable();
        }
    };

    const fetchSpotifyToken = async (): Promise<string | null> => {
        const { tenantId, sessionKey } = useAegisStore.getState();
        if (!tenantId || !sessionKey) return null;
        try {
            const res = await fetch(`${getApiBase()}/api/oauth/spotify/token`, {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) return null;
            const data = await res.json();
            return typeof data?.access_token === 'string' ? data.access_token : null;
        } catch {
            return null;
        }
    };

    const playSpotifyOnDevice = async (deviceId: string, rawTrackId: string) => {
        const token = await fetchSpotifyToken();
        if (!token) {
            setSpotifySdkFailed(true);
            setPlayerReady(true);
            return;
        }
        const trackId = rawTrackId.replace('spotify:track:', '');
        const uri = `spotify:track:${trackId}`;

        // Retry with backoff while Spotify's cluster propagates a brand-new device_id.
        const retryDelays = [0, 450, 900, 1600];
        let started = false;
        let lastStatus = 0;

        for (let attempt = 0; attempt < retryDelays.length; attempt += 1) {
            const delay = retryDelays[attempt];
            if (delay > 0) {
                await new Promise((resolve) => window.setTimeout(resolve, delay));
            }
            try {
                const res = await fetch(
                    `https://api.spotify.com/v1/me/player/play?device_id=${encodeURIComponent(deviceId)}`,
                    {
                        method: 'PUT',
                        headers: {
                            Authorization: `Bearer ${token}`,
                            'Content-Type': 'application/json',
                        },
                        body: JSON.stringify({ uris: [uri] }),
                    },
                );
                lastStatus = res.status;
                if (res.ok || res.status === 204) {
                    started = true;
                    break;
                }
                if (![404, 429, 502, 503].includes(res.status)) {
                    break;
                }
            } catch {
                // Transient network glitch; continue retrying.
            }
        }

        if (!started) {
            // Only downgrade to iframe on real auth/account failures; keep native controls otherwise.
            if (lastStatus === 401 || lastStatus === 403) {
                setSpotifySdkFailed(true);
            } else {
                needsPlayActivationRef.current = true;
                setPlaying(false);
            }
            setPlayerReady(true);
            return;
        }

        needsPlayActivationRef.current = false;
        setSpotifySdkFailed(false);
        setPlayerReady(true);
        setPlaying(true);

        // Eagerly populate duration/title/thumb on Track #1 without waiting for a state push.
        const syncSpotifyState = async () => {
            try {
                const st = await spotifyPlayerRef.current?.getCurrentState?.();
                if (!st) return;
                if (typeof st.position === 'number') setPositionMs(st.position);
                if (typeof st.duration === 'number' && st.duration > 0) setDurationMs(st.duration);
                const tr = st.track_window?.current_track;
                if (tr?.name) {
                    const artist = tr.artists?.[0]?.name || '';
                    setResolvedTitle(artist ? `${artist} — ${tr.name}` : tr.name);
                    const img = tr.album?.images?.[0]?.url;
                    if (img) setSpotifyThumb(img);
                }
            } catch {
                // Ignore transient state-poll failure.
            }
        };

        window.setTimeout(() => { void syncSpotifyState(); }, 350);
        window.setTimeout(() => { void syncSpotifyState(); }, 1000);

        if (trackId) {
            void fetch(`https://api.spotify.com/v1/tracks/${encodeURIComponent(trackId)}`, {
                headers: { Authorization: `Bearer ${token}` },
            })
                .then((r) => (r.ok ? r.json() : null))
                .then((meta: { name?: string; duration_ms?: number; artists?: { name?: string }[]; album?: { images?: { url?: string }[] } } | null) => {
                    if (!meta) return;
                    if (typeof meta.duration_ms === 'number' && meta.duration_ms > 0) {
                        setDurationMs((prev) => (prev > 0 ? prev : meta.duration_ms ?? 0));
                    }
                    if (meta.name) {
                        const artist = meta.artists?.[0]?.name || '';
                        setResolvedTitle((prev) => prev || (artist ? `${artist} — ${meta.name}` : meta.name ?? ''));
                    }
                    const img = meta.album?.images?.[0]?.url;
                    if (img) setSpotifyThumb((prev) => prev || img);
                })
                .catch(() => {});
        }
    };

    useEffect(() => {
        if (!window.YT) {
            const tag = document.createElement('script');
            tag.src = 'https://www.youtube.com/iframe_api';
            document.head.appendChild(tag);
        }
        // Preload Spotify Web Playback SDK so Track #1 does not hit a cold-load race.
        if (!window.Spotify?.Player && !document.getElementById('aegis-spotify-sdk')) {
            const sdkTag = document.createElement('script');
            sdkTag.id = 'aegis-spotify-sdk';
            sdkTag.src = 'https://sdk.scdn.co/spotify-player.js';
            sdkTag.async = true;
            document.head.appendChild(sdkTag);
        }

        const unlockAutoplay = () => {
            void spotifyPlayerRef.current?.activateElement?.().catch(() => {});
        };
        window.addEventListener('pointerdown', unlockAutoplay, { passive: true });
        window.addEventListener('keydown', unlockAutoplay, { passive: true });
        return () => {
            window.removeEventListener('pointerdown', unlockAutoplay);
            window.removeEventListener('keydown', unlockAutoplay);
        };
    }, []);

    useEffect(() => () => {
        spotifyPlayerRef.current?.disconnect();
        spotifyPlayerRef.current = null;
        spotifyDeviceIdRef.current = null;
    }, []);

    useEffect(() => {
        if (!currentTrack) {
            setPositionMs(0);
            setDurationMs(0);
            if (spotifyPlayerRef.current) {
                void spotifyPlayerRef.current.pause().catch(() => {});
            }
            if (playerRef.current) {
                playerRef.current.destroy();
                playerRef.current = null;
            }
            return;
        }

        if (currentTrack.provider === 'spotify') {
            if (playerRef.current) {
                playerRef.current.destroy();
                playerRef.current = null;
            }
            spotifyWasPlayingRef.current = false;
            spotifyEndedLockRef.current = false;
            setSpotifySdkFailed(false);
            setSpotifyThumb('');
            setResolvedTitle(currentTrack.title);
            setPositionMs(0);
            setDurationMs(0);

            if (spotifyDeviceIdRef.current && spotifyPlayerRef.current) {
                void playSpotifyOnDevice(spotifyDeviceIdRef.current, currentTrack.videoId);
                return;
            }

            if (spotifyPlayerRef.current && !spotifyDeviceIdRef.current) {
                setSpotifySdkFailed(true);
                setPlayerReady(true);
                return;
            }

            const sdkFallbackTimer = window.setTimeout(() => {
                if (!spotifyDeviceIdRef.current) {
                    setSpotifySdkFailed(true);
                    setPlayerReady(true);
                }
            }, 15000);

            const initSpotifySdk = () => {
                if (!window.Spotify?.Player) {
                    setSpotifySdkFailed(true);
                    return;
                }
                if (spotifyPlayerRef.current) {
                    if (!spotifyDeviceIdRef.current) {
                        setSpotifySdkFailed(true);
                        setPlayerReady(true);
                    }
                    return;
                }

                const spPlayer = new window.Spotify.Player({
                    name: 'Aegis OS Web Player',
                    getOAuthToken: (cb) => {
                        void fetchSpotifyToken().then((tok) => {
                            if (tok) {
                                cb(tok);
                            } else {
                                spPlayer.disconnect();
                                spotifyPlayerRef.current = null;
                                setSpotifySdkFailed(true);
                                setPlayerReady(true);
                            }
                        });
                    },
                    volume: useMusicStore.getState().volume / 100,
                });

                spPlayer.addListener('ready', ({ device_id }: { device_id: string }) => {
                    window.clearTimeout(sdkFallbackTimer);
                    setSpotifySdkFailed(false);
                    spotifyDeviceIdRef.current = device_id;
                    const activeTrack = useMusicStore.getState().currentTrack;
                    if (activeTrack?.provider === 'spotify') {
                        void playSpotifyOnDevice(device_id, activeTrack.videoId);
                    }
                });

                spPlayer.addListener('player_state_changed', (state: SpotifyPlaybackState) => {
                    if (!state) return;
                    if (!state.paused) {
                        spotifyWasPlayingRef.current = true;
                        spotifyEndedLockRef.current = false;
                    } else if (
                        spotifyWasPlayingRef.current &&
                        state.position === 0 &&
                        !spotifyEndedLockRef.current
                    ) {
                        spotifyEndedLockRef.current = true;
                        spotifyWasPlayingRef.current = false;
                        const res = useMusicStore.getState().handleTrackEnded();
                        if (res === 'need_related') {
                            void fetchRelatedAndAdvance(true);
                        }
                        return;
                    }
                    setPlaying(!state.paused);
                    if (typeof state.position === 'number') setPositionMs(state.position);
                    if (typeof state.duration === 'number') setDurationMs(state.duration);
                    const track = state.track_window?.current_track;
                    if (track?.name) {
                        const artist = track.artists?.[0]?.name || '';
                        setResolvedTitle(artist ? `${artist} — ${track.name}` : track.name);
                        const img = track.album?.images?.[0]?.url;
                        if (img) setSpotifyThumb(img);
                    }
                });

                for (const errEvt of [
                    'initialization_error',
                    'authentication_error',
                    'account_error',
                ]) {
                    spPlayer.addListener(errEvt, () => {
                        setSpotifySdkFailed(true);
                        setPlayerReady(true);
                    });
                }

                // Autoplay/playback hiccups should keep native Aegis controls ready for 1-click Play.
                for (const softEvt of ['playback_error', 'autoplay_failed']) {
                    spPlayer.addListener(softEvt, () => {
                        needsPlayActivationRef.current = true;
                        setPlaying(false);
                        setPlayerReady(true);
                    });
                }

                spotifyPlayerRef.current = spPlayer;
                void spPlayer.connect().then((ok) => {
                    if (!ok) {
                        setSpotifySdkFailed(true);
                        setPlayerReady(true);
                    }
                });
            };

            if (window.Spotify?.Player) {
                initSpotifySdk();
            } else {
                window.onSpotifyWebPlaybackSDKReady = initSpotifySdk;
                if (!document.getElementById('aegis-spotify-sdk')) {
                    const sdkTag = document.createElement('script');
                    sdkTag.id = 'aegis-spotify-sdk';
                    sdkTag.src = 'https://sdk.scdn.co/spotify-player.js';
                    sdkTag.async = true;
                    document.head.appendChild(sdkTag);
                }
            }
            return () => {
                window.clearTimeout(sdkFallbackTimer);
            };
        }

        const videoId = currentTrack.videoId;

        const initPlayer = () => {
            if (playerRef.current) {
                playerRef.current.destroy();
            }

            playerRef.current = new window.YT.Player('aegis-yt-player', {
                height: '1',
                width: '1',
                videoId,
                playerVars: {
                    autoplay: 1,
                    controls: 0,
                    disablekb: 1,
                    iv_load_policy: 3,
                    modestbranding: 1,
                    rel: 0,
                },
                events: {
                    onReady: (e: { target: YouTubePlayer }) => {
                        e.target.setVolume(useMusicStore.getState().volume);
                        const data = e.target.getVideoData();
                        setResolvedTitle(data.title || currentTrack.title);
                        setPositionMs(0);
                        const dur = e.target.getDuration?.() ?? 0;
                        setDurationMs(dur > 0 ? dur * 1000 : 0);
                        setPlayerReady(true);
                    },
                    onStateChange: (e: { data: number }) => {
                        if (e.data === window.YT.PlayerState.PLAYING) setPlaying(true);
                        if (e.data === window.YT.PlayerState.PAUSED) setPlaying(false);
                        if (e.data === window.YT.PlayerState.ENDED) {
                            const res = useMusicStore.getState().handleTrackEnded();
                            if (res === 'need_related') {
                                void fetchRelatedAndAdvance(true);
                            }
                        }
                    },
                },
            });
        };

        if (window.YT?.Player) {
            initPlayer();
        } else {
            window.onYouTubeIframeAPIReady = initPlayer;
        }

        return () => {
            playerRef.current?.destroy();
            playerRef.current = null;
        };
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [currentTrack, setPlayerReady, setPlaying]);

    useEffect(() => {
        if (!playerReady || !isPlaying || !currentTrack || (currentTrack.provider === 'spotify' && spotifySdkFailed)) {
            return;
        }
        const timer = window.setInterval(() => {
            if (currentTrack.provider === 'spotify') {
                void spotifyPlayerRef.current?.getCurrentState?.().then((st) => {
                    if (!st) return;
                    if (typeof st.position === 'number') setPositionMs(st.position);
                    if (typeof st.duration === 'number') setDurationMs(st.duration);
                });
                return;
            }
            const cur = playerRef.current?.getCurrentTime?.() ?? 0;
            const dur = playerRef.current?.getDuration?.() ?? 0;
            if (cur >= 0) setPositionMs(cur * 1000);
            if (dur > 0) setDurationMs(dur * 1000);
        }, 1000);
        return () => window.clearInterval(timer);
    }, [playerReady, isPlaying, currentTrack, spotifySdkFailed]);

    useEffect(() => {
        if (currentTrack?.provider === 'spotify') {
            if (!playerReady || !spotifyPlayerRef.current || spotifySdkFailed) return;
            if (isPlaying) void spotifyPlayerRef.current.resume();
            else void spotifyPlayerRef.current.pause();
            return;
        }
        if (!playerReady || !playerRef.current) return;
        if (isPlaying) playerRef.current.playVideo();
        else playerRef.current.pauseVideo();
    }, [isPlaying, playerReady, currentTrack?.provider, spotifySdkFailed]);

    useEffect(() => {
        if (currentTrack?.provider === 'spotify') {
            if (spotifyPlayerRef.current && !spotifySdkFailed) {
                const clamped = Math.max(0, Math.min(1, volume / 100));
                void spotifyPlayerRef.current.setVolume(clamped).catch(() => {});
            }
            return;
        }
        if (playerRef.current && playerReady) {
            playerRef.current.setVolume(Math.max(0, Math.min(100, volume)));
        }
    }, [volume, playerReady, currentTrack?.provider, spotifySdkFailed]);

    useEffect(() => {
        if (replayNonce === 0) return;
        if (currentTrack?.provider === 'spotify') {
            if (spotifyPlayerRef.current && playerReady && !spotifySdkFailed) {
                void spotifyPlayerRef.current.seek(0).then(() => spotifyPlayerRef.current?.resume());
            }
            return;
        }
        if (playerRef.current && playerReady) {
            playerRef.current.seekTo(0, true);
            playerRef.current.playVideo();
        }
    }, [replayNonce, currentTrack?.provider, playerReady, spotifySdkFailed]);

    const togglePlay = () => {
        if (currentTrack?.provider === 'spotify' && !spotifySdkFailed && spotifyPlayerRef.current) {
            void spotifyPlayerRef.current.activateElement?.().catch(() => {});
            if (!isPlaying && needsPlayActivationRef.current && spotifyDeviceIdRef.current) {
                needsPlayActivationRef.current = false;
                void playSpotifyOnDevice(spotifyDeviceIdRef.current, currentTrack.videoId);
                return;
            }
        }
        setPlaying(!isPlaying);
    };

    const handleNext = () => {
        const res = nextTrack(false);
        if (res === 'need_related') {
            void fetchRelatedAndAdvance(false);
        }
    };

    const handlePrev = () => {
        prevTrack();
    };

    const handleVolumeChange = (e: React.ChangeEvent<HTMLInputElement>) => {
        const nextVol = Number(e.target.value);
        if (nextVol > 0) prevVolumeRef.current = nextVol;
        setVolume(nextVol);
    };

    const handleToggleMute = () => {
        if (volume > 0) {
            prevVolumeRef.current = volume;
            setVolume(0);
        } else {
            setVolume(prevVolumeRef.current > 0 ? prevVolumeRef.current : 80);
        }
    };

    const handleSeek = (e: React.ChangeEvent<HTMLInputElement>) => {
        const nextMs = Number(e.target.value);
        setPositionMs(nextMs);
        if (currentTrack?.provider === 'spotify') {
            if (spotifyPlayerRef.current && playerReady && !spotifySdkFailed) {
                void spotifyPlayerRef.current.seek(nextMs);
            }
            return;
        }
        if (playerRef.current && playerReady) {
            playerRef.current.seekTo(nextMs / 1000, true);
        }
    };

    const isSpotifyEmbed = currentTrack?.provider === 'spotify' && spotifySdkFailed;

    return (
        <>
            <div id="aegis-yt-player" style={{ position: 'absolute', opacity: 0, pointerEvents: 'none', width: 1, height: 1 }} />

            <AnimatePresence>
                {isPlayerVisible && currentTrack && (
                    <motion.div
                        initial={{ y: 100, opacity: 0 }}
                        animate={{ y: 0, opacity: 1 }}
                        exit={{ y: 100, opacity: 0 }}
                        transition={{ type: 'spring', damping: 20, stiffness: 300 }}
                        className="fixed bottom-6 right-6 z-[200]"
                    >
                        <div className={`
                            glass border border-aegis-cyan/20 rounded-2xl shadow-2xl
                            bg-black/80 backdrop-blur-xl overflow-hidden
                            transition-all duration-300
                            ${isMinimized ? 'w-14 h-14' : 'w-80'}
                        `}>
                            {isMinimized ? (
                                <button
                                    onClick={() => setIsMinimized(false)}
                                    className="w-full h-full flex items-center justify-center text-aegis-cyan relative"
                                >
                                    <Music2 className="w-5 h-5" />
                                    {isPlaying && (
                                        <span className="absolute top-1 right-1 w-2 h-2 bg-green-500 rounded-full animate-pulse" />
                                    )}
                                </button>
                            ) : (
                                <div className="p-4">
                                    <div className="flex items-center justify-between mb-3">
                                        <div className="flex items-center gap-2">
                                            <Music2 className="w-3.5 h-3.5 text-aegis-cyan" />
                                            <span className="text-[9px] font-mono text-aegis-cyan/60 uppercase tracking-widest">
                                                {currentTrack.provider === 'spotify' ? 'Spotify' : 'Aegis Music'}
                                            </span>
                                        </div>
                                        <div className="flex items-center gap-1">
                                            <button
                                                onClick={() => setIsMinimized(true)}
                                                className="p-1 text-white/30 hover:text-white/70 transition-colors"
                                            >
                                                <ChevronDown className="w-3.5 h-3.5" />
                                            </button>
                                            <button
                                                onClick={closePlayer}
                                                className="p-1 text-white/30 hover:text-red-400 transition-colors"
                                            >
                                                <X className="w-3.5 h-3.5" />
                                            </button>
                                        </div>
                                    </div>

                                    {isSpotifyEmbed && (
                                        <iframe
                                            title="Spotify Player"
                                            src={`https://open.spotify.com/embed/track/${encodeURIComponent(currentTrack.videoId.replace('spotify:track:', ''))}?utm_source=generator&autoplay=1`}
                                            width="100%"
                                            height="80"
                                            frameBorder="0"
                                            allow="autoplay; clipboard-write; encrypted-media; fullscreen; picture-in-picture"
                                            loading="lazy"
                                            className="rounded-xl mb-3"
                                        />
                                    )}

                                    {!isSpotifyEmbed && (
                                        <div className="flex items-center gap-3 mb-4">
                                            {(spotifyThumb || currentTrack.thumbnail) && (
                                                <img
                                                    src={spotifyThumb || currentTrack.thumbnail}
                                                    alt="thumbnail"
                                                    className="w-12 h-12 rounded-lg object-cover"
                                                />
                                            )}
                                            <div className="flex-1 min-w-0">
                                                <p className="text-xs font-mono text-white font-bold truncate leading-tight">
                                                    {resolvedTitle || currentTrack.title || 'Cargando...'}
                                                </p>
                                                <p className="text-[10px] font-mono text-white/40 truncate mt-0.5">
                                                    {currentTrack.channel}
                                                </p>
                                            </div>
                                        </div>
                                    )}

                                    {!isSpotifyEmbed && (
                                        <div className="mb-3">
                                            <input
                                                type="range"
                                                min="0"
                                                max={durationMs > 0 ? durationMs : 1}
                                                value={durationMs > 0 ? Math.min(positionMs, durationMs) : 0}
                                                disabled={durationMs <= 0}
                                                onChange={handleSeek}
                                                aria-label="Progreso de reproducción"
                                                className="w-full h-1 accent-aegis-cyan cursor-pointer disabled:opacity-40 disabled:cursor-default"
                                            />
                                            <div className="flex justify-between text-[9px] font-mono text-white/35 mt-1">
                                                <span>{formatTime(positionMs)}</span>
                                                <span>{durationMs > 0 ? formatTime(durationMs) : '--:--'}</span>
                                            </div>
                                        </div>
                                    )}

                                    <div className="flex items-center justify-between gap-2 mb-3">
                                        <button
                                            type="button"
                                            onClick={toggleShuffle}
                                            title={shuffle ? 'Aleatorio activado' : 'Aleatorio desactivado'}
                                            className={`p-1.5 rounded-lg transition-colors ${
                                                shuffle
                                                    ? 'text-aegis-cyan bg-aegis-cyan/15'
                                                    : 'text-white/35 hover:text-white/70'
                                            }`}
                                        >
                                            <Shuffle className="w-3.5 h-3.5" />
                                        </button>

                                        <button
                                            type="button"
                                            onClick={handlePrev}
                                            title="Anterior"
                                            className="p-1.5 text-white/60 hover:text-white transition-colors"
                                        >
                                            <SkipBack className="w-4 h-4" />
                                        </button>

                                        {!isSpotifyEmbed && (
                                            <button
                                                onClick={togglePlay}
                                                disabled={!playerReady}
                                                className={`
                                                    w-10 h-10 rounded-full flex items-center justify-center
                                                    transition-all duration-200
                                                    ${playerReady
                                                        ? 'bg-aegis-cyan text-black hover:scale-105 active:scale-95'
                                                        : 'bg-white/10 text-white/30 cursor-wait'
                                                    }
                                                `}
                                            >
                                                {!playerReady ? (
                                                    <span className="w-4 h-4 border-2 border-white/30 border-t-white rounded-full animate-spin" />
                                                ) : isPlaying ? (
                                                    <Pause className="w-4 h-4" />
                                                ) : (
                                                    <Play className="w-4 h-4 ml-0.5" />
                                                )}
                                            </button>
                                        )}

                                        <button
                                            type="button"
                                            onClick={handleNext}
                                            title="Siguiente"
                                            className="p-1.5 text-white/60 hover:text-white transition-colors"
                                        >
                                            <SkipForward className="w-4 h-4" />
                                        </button>

                                        <button
                                            type="button"
                                            onClick={cycleRepeatMode}
                                            title={
                                                repeatMode === 'one'
                                                    ? 'Bucle: repetir tema'
                                                    : repeatMode === 'all'
                                                      ? 'Bucle: repetir lista'
                                                      : 'Bucle desactivado'
                                            }
                                            className={`p-1.5 rounded-lg transition-colors ${
                                                repeatMode !== 'off'
                                                    ? 'text-aegis-cyan bg-aegis-cyan/15'
                                                    : 'text-white/35 hover:text-white/70'
                                            }`}
                                        >
                                            {repeatMode === 'one' ? (
                                                <Repeat1 className="w-3.5 h-3.5" />
                                            ) : (
                                                <Repeat className="w-3.5 h-3.5" />
                                            )}
                                        </button>
                                    </div>

                                    {!isSpotifyEmbed && (
                                        <div className="flex items-center gap-2">
                                            <button
                                                type="button"
                                                onClick={handleToggleMute}
                                                aria-label={volume === 0 ? 'Activar sonido' : 'Silenciar'}
                                                className="text-white/40 hover:text-white transition-colors"
                                            >
                                                {volume === 0
                                                    ? <VolumeX className="w-4 h-4" />
                                                    : <Volume2 className="w-4 h-4" />
                                                }
                                            </button>
                                            <input
                                                type="range"
                                                min="0"
                                                max="100"
                                                value={volume}
                                                onChange={handleVolumeChange}
                                                aria-label="Volumen"
                                                className="flex-1 h-1 accent-aegis-cyan cursor-pointer"
                                            />
                                            <span className="text-[9px] font-mono text-white/30 w-6 text-right">
                                                {volume}
                                            </span>
                                        </div>
                                    )}
                                </div>
                            )}
                        </div>
                    </motion.div>
                )}
            </AnimatePresence>
        </>
    );
};

export default MusicPlayer;
