import React, { useEffect, useRef, useState } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Play, Pause, Volume2, VolumeX, X, Music2, ChevronDown, Shuffle, Repeat, Repeat1, SkipBack, SkipForward } from 'lucide-react';
import { useMusicStore } from '../store/musicStore';
import { useAegisStore } from '../store/useAegisStore';
import { getApiBase } from './connected_accounts/types';

interface SpotifyPlaybackState {
    paused?: boolean;
    position?: number;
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
    pause: () => Promise<void>;
    resume: () => Promise<void>;
    seek: (positionMs: number) => Promise<void>;
    setVolume: (vol: number) => Promise<void>;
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
    setVolume: (vol: number) => void;
    getVolume: () => number;
    getVideoData: () => { title: string; author: string };
    destroy: () => void;
}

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
    const [isMinimized, setIsMinimized] = useState(false);
    const [showVolume, setShowVolume] = useState(false);
    const [resolvedTitle, setResolvedTitle] = useState('');
    const [spotifyThumb, setSpotifyThumb] = useState('');
    const [spotifySdkFailed, setSpotifySdkFailed] = useState(false);

    const fetchRelatedAndAdvance = async () => {
        const { currentTrack: active, queue, appendQueue, nextTrack: advance, setPlaying: setPlay } =
            useMusicStore.getState();
        const { tenantId, sessionKey } = useAegisStore.getState();
        if (!active || !tenantId || !sessionKey) {
            setPlay(false);
            return;
        }
        const seedQuery = (resolvedTitle || active.title || active.channel || '').trim();
        if (!seedQuery) {
            setPlay(false);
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
                setPlay(false);
                return;
            }
            const data = await res.json();
            const tracks = Array.isArray(data?.tracks) ? data.tracks : [];
            if (tracks.length > 0) {
                appendQueue(tracks);
                advance();
            } else {
                setPlay(false);
            }
        } catch {
            setPlay(false);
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
            return;
        }
        const uri = rawTrackId.startsWith('spotify:track:')
            ? rawTrackId
            : `spotify:track:${rawTrackId}`;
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
            if (!res.ok && res.status !== 204) {
                setSpotifySdkFailed(true);
            } else {
                setPlayerReady(true);
                setPlaying(true);
            }
        } catch {
            setSpotifySdkFailed(true);
        }
    };

    useEffect(() => {
        if (window.YT) return;
        const tag = document.createElement('script');
        tag.src = 'https://www.youtube.com/iframe_api';
        document.head.appendChild(tag);
    }, []);

    useEffect(() => {
        if (!currentTrack) {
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

            if (spotifyDeviceIdRef.current && spotifyPlayerRef.current) {
                void playSpotifyOnDevice(spotifyDeviceIdRef.current, currentTrack.videoId);
                return;
            }

            const initSpotifySdk = () => {
                if (!window.Spotify?.Player) {
                    setSpotifySdkFailed(true);
                    return;
                }
                if (spotifyPlayerRef.current) return;

                const spPlayer = new window.Spotify.Player({
                    name: 'Aegis OS Web Player',
                    getOAuthToken: (cb) => {
                        void fetchSpotifyToken().then((tok) => {
                            if (tok) cb(tok);
                        });
                    },
                    volume: volume / 100,
                });

                spPlayer.addListener('ready', ({ device_id }: { device_id: string }) => {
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
                            void fetchRelatedAndAdvance();
                        }
                        return;
                    }
                    setPlaying(!state.paused);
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
                    'playback_error',
                ]) {
                    spPlayer.addListener(errEvt, () => {
                        setSpotifySdkFailed(true);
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
            return;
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
                        e.target.setVolume(volume);
                        const data = e.target.getVideoData();
                        setResolvedTitle(data.title || currentTrack.title);
                        setPlayerReady(true);
                    },
                    onStateChange: (e: { data: number }) => {
                        if (e.data === window.YT.PlayerState.PLAYING) setPlaying(true);
                        if (e.data === window.YT.PlayerState.PAUSED) setPlaying(false);
                        if (e.data === window.YT.PlayerState.ENDED) {
                            const res = useMusicStore.getState().handleTrackEnded();
                            if (res === 'need_related') {
                                void fetchRelatedAndAdvance();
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
    }, [currentTrack, setPlayerReady, setPlaying, volume]);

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
            if (spotifyPlayerRef.current && playerReady && !spotifySdkFailed) {
                void spotifyPlayerRef.current.setVolume(volume / 100);
            }
            return;
        }
        if (playerRef.current && playerReady) {
            playerRef.current.setVolume(volume);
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

    const togglePlay = () => setPlaying(!isPlaying);

    const handleNext = () => {
        const res = nextTrack(false);
        if (res === 'need_related') {
            void fetchRelatedAndAdvance();
        }
    };

    const handlePrev = () => {
        prevTrack();
    };

    const handleVolumeChange = (e: React.ChangeEvent<HTMLInputElement>) => {
        setVolume(Number(e.target.value));
    };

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

                                    {currentTrack.provider === 'spotify' && spotifySdkFailed && (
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

                                    <div className="flex items-center gap-2">
                                        <button
                                            onClick={() => setShowVolume(!showVolume)}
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
                                            className="flex-1 h-1 accent-aegis-cyan cursor-pointer"
                                        />
                                        <span className="text-[9px] font-mono text-white/30 w-6 text-right">
                                            {volume}
                                        </span>
                                    </div>

                                    {isPlaying && (
                                        <div className="mt-3 h-0.5 bg-white/10 rounded-full overflow-hidden">
                                            <motion.div
                                                className="h-full bg-aegis-cyan rounded-full"
                                                animate={{ width: ['0%', '100%'] }}
                                                transition={{ duration: 300, repeat: Infinity, ease: 'linear' }}
                                            />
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
