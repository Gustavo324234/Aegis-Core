import React, { useEffect, useRef, useState, useCallback } from 'react';
import {
  View,
  Text,
  TouchableOpacity,
  StyleSheet,
  Linking,
  ActivityIndicator,
} from 'react-native';
import { Ionicons, MaterialCommunityIcons } from '@expo/vector-icons';
import { useMusicStore } from '@/stores/musicStore';
import { useAuthStore } from '@/stores/authStore';
import * as bffClient from '@/services/bffClient';

export default function MusicPlayer() {
  const {
    currentTrack,
    isPlaying,
    volume,
    isPlayerVisible,
    shuffle,
    repeatMode,
    replayNonce,
    setPlaying,
    toggleShuffle,
    cycleRepeatMode,
    nextTrack,
    prevTrack,
    handleTrackEnded,
    closePlayer,
  } = useMusicStore();

  const { serverUrl, tenantId, sessionKey } = useAuthStore();
  const [loadingRelated, setLoadingRelated] = useState(false);
  const [statusHint, setStatusHint] = useState<string | null>(null);
  const lastStartedTrackKeyRef = useRef<string | null>(null);
  const endedLockRef = useRef(false);

  const fetchRelatedAndAdvance = useCallback(async () => {
    const { currentTrack: active, queue, appendQueue, nextTrack: advance, setPlaying: setPlay } =
      useMusicStore.getState();
    if (!active || !serverUrl || !tenantId || !sessionKey) {
      setPlay(false);
      return;
    }
    const seedQuery = (active.title || active.channel || '').trim();
    if (!seedQuery) {
      setPlay(false);
      return;
    }

    setLoadingRelated(true);
    try {
      const tracks = await bffClient.fetchRelatedTracks(serverUrl, tenantId, sessionKey, {
        provider: active.provider,
        query: seedQuery,
        excludeIds: queue.map((t) => t.videoId),
      });
      if (tracks.length > 0) {
        appendQueue(tracks);
        advance();
      } else {
        setPlay(false);
      }
    } finally {
      setLoadingRelated(false);
    }
  }, [serverUrl, tenantId, sessionKey]);

  const cleanSpotifyId = (rawId: string) => rawId.replace(/^spotify:track:/, '');

  const triggerSpotifyPlay = useCallback(
    async (rawTrackId: string) => {
      if (!serverUrl || !tenantId || !sessionKey) return;
      const token = await bffClient.fetchSpotifyToken(serverUrl, tenantId, sessionKey);
      if (!token) {
        setStatusHint('Tocá el ícono externo para abrir en Spotify');
        return;
      }

      const id = cleanSpotifyId(rawTrackId);
      const uri = `spotify:track:${id}`;
      try {
        const res = await fetch('https://api.spotify.com/v1/me/player/play', {
          method: 'PUT',
          headers: {
            Authorization: `Bearer ${token}`,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({ uris: [uri] }),
        });
        if (res.status === 404) {
          setStatusHint('Abrí Spotify en tu dispositivo o tocá el enlace externo');
        } else if (!res.ok && res.status !== 204) {
          setStatusHint('Control remoto Spotify no disponible (Free/sin dispositivo)');
        } else {
          setStatusHint(null);
        }
      } catch {
        setStatusHint('Sin conexión con Spotify Connect');
      }
    },
    [serverUrl, tenantId, sessionKey],
  );

  // Sync play/pause/track changes to Spotify Connect when provider is spotify
  useEffect(() => {
    if (!isPlayerVisible || !currentTrack) return;
    const trackKey = `${currentTrack.provider}:${currentTrack.videoId}:${replayNonce}`;

    if (currentTrack.provider === 'spotify') {
      if (lastStartedTrackKeyRef.current !== trackKey && isPlaying) {
        lastStartedTrackKeyRef.current = trackKey;
        endedLockRef.current = false;
        void triggerSpotifyPlay(currentTrack.videoId);
      }
    } else {
      setStatusHint('YouTube listo · Tocá abrir para reproducir');
      lastStartedTrackKeyRef.current = trackKey;
    }
  }, [isPlayerVisible, currentTrack, isPlaying, replayNonce, triggerSpotifyPlay]);

  // Sync volume changes to Spotify Connect
  useEffect(() => {
    if (!isPlayerVisible || currentTrack?.provider !== 'spotify') return;
    if (!serverUrl || !tenantId || !sessionKey) return;
    let cancelled = false;
    void (async () => {
      const token = await bffClient.fetchSpotifyToken(serverUrl, tenantId, sessionKey);
      if (!token || cancelled) return;
      await fetch(
        `https://api.spotify.com/v1/me/player/volume?volume_percent=${Math.round(volume)}`,
        {
          method: 'PUT',
          headers: { Authorization: `Bearer ${token}` },
        },
      ).catch(() => {});
    })();
    return () => {
      cancelled = true;
    };
  }, [volume, isPlayerVisible, currentTrack?.provider, serverUrl, tenantId, sessionKey]);

  // Poll Spotify playback state to detect natural track end and advance queue
  useEffect(() => {
    if (!isPlayerVisible || !isPlaying || currentTrack?.provider !== 'spotify') return;
    if (!serverUrl || !tenantId || !sessionKey) return;

    const interval = setInterval(async () => {
      const token = await bffClient.fetchSpotifyToken(serverUrl, tenantId, sessionKey);
      if (!token) return;
      try {
        const res = await fetch('https://api.spotify.com/v1/me/player', {
          headers: { Authorization: `Bearer ${token}` },
        });
        if (!res.ok || res.status === 204) return;
        const state = await res.json();
        const activeId = state?.item?.id as string | undefined;
        const expectedId = cleanSpotifyId(currentTrack.videoId);
        const durationMs = Number(state?.item?.duration_ms ?? 0);
        const progressMs = Number(state?.progress_ms ?? 0);
        const spotifyPaused = state?.is_playing === false;

        if (
          !endedLockRef.current &&
          activeId === expectedId &&
          spotifyPaused &&
          durationMs > 0 &&
          progressMs >= durationMs - 2500
        ) {
          endedLockRef.current = true;
          const result = handleTrackEnded();
          if (result === 'need_related') {
            await fetchRelatedAndAdvance();
          }
        }
      } catch {
        // Ignore transient polling errors
      }
    }, 4000);

    return () => clearInterval(interval);
  }, [
    isPlayerVisible,
    isPlaying,
    currentTrack,
    serverUrl,
    tenantId,
    sessionKey,
    handleTrackEnded,
    fetchRelatedAndAdvance,
  ]);

  if (!isPlayerVisible || !currentTrack) return null;

  const isSpotify = currentTrack.provider === 'spotify';
  const accentColor = isSpotify ? '#1DB954' : '#FF4444';

  const handlePlayPause = async () => {
    const next = !isPlaying;
    setPlaying(next);
    if (isSpotify && serverUrl && tenantId && sessionKey) {
      const token = await bffClient.fetchSpotifyToken(serverUrl, tenantId, sessionKey);
      if (token) {
        const endpoint = next
          ? 'https://api.spotify.com/v1/me/player/play'
          : 'https://api.spotify.com/v1/me/player/pause';
        await fetch(endpoint, {
          method: 'PUT',
          headers: { Authorization: `Bearer ${token}` },
        }).catch(() => {});
      }
    }
  };

  const handleNext = async () => {
    const res = nextTrack(false);
    if (res === 'need_related') {
      await fetchRelatedAndAdvance();
    }
  };

  const handleOpenExternal = () => {
    if (isSpotify) {
      const id = cleanSpotifyId(currentTrack.videoId);
      void Linking.openURL(`https://open.spotify.com/track/${encodeURIComponent(id)}`);
    } else {
      void Linking.openURL(`https://www.youtube.com/watch?v=${encodeURIComponent(currentTrack.videoId)}`);
    }
  };

  return (
    <View style={styles.container}>
      <View style={styles.topRow}>
        <View style={[styles.providerBadge, { borderColor: `${accentColor}55` }]}>
          <MaterialCommunityIcons
            name={isSpotify ? 'spotify' : 'youtube'}
            size={14}
            color={accentColor}
          />
        </View>
        <View style={styles.meta}>
          <Text style={styles.title} numberOfLines={1}>
            {currentTrack.title}
          </Text>
          <Text style={styles.subtitle} numberOfLines={1}>
            {statusHint || currentTrack.channel || (isSpotify ? 'Spotify' : 'YouTube')}
          </Text>
        </View>
        <TouchableOpacity onPress={handleOpenExternal} style={styles.iconBtn} hitSlop={8}>
          <Ionicons name="open-outline" size={16} color="#9CA3AF" />
        </TouchableOpacity>
        <TouchableOpacity onPress={closePlayer} style={styles.iconBtn} hitSlop={8}>
          <Ionicons name="close" size={18} color="#9CA3AF" />
        </TouchableOpacity>
      </View>

      <View style={styles.controlsRow}>
        <TouchableOpacity
          onPress={toggleShuffle}
          style={[styles.ctrlBtn, shuffle && styles.ctrlBtnActive]}
          accessibilityLabel="Aleatorio"
        >
          <Ionicons name="shuffle" size={16} color={shuffle ? '#00E5CC' : '#6B7280'} />
        </TouchableOpacity>

        <TouchableOpacity onPress={() => prevTrack()} style={styles.ctrlBtn} accessibilityLabel="Anterior">
          <Ionicons name="play-skip-back" size={18} color="#E5E7EB" />
        </TouchableOpacity>

        <TouchableOpacity
          onPress={handlePlayPause}
          style={[styles.playBtn, { backgroundColor: accentColor }]}
          accessibilityLabel={isPlaying ? 'Pausar' : 'Reproducir'}
        >
          <Ionicons name={isPlaying ? 'pause' : 'play'} size={18} color="#000" />
        </TouchableOpacity>

        <TouchableOpacity
          onPress={handleNext}
          style={styles.ctrlBtn}
          disabled={loadingRelated}
          accessibilityLabel="Siguiente"
        >
          {loadingRelated ? (
            <ActivityIndicator size="small" color="#00E5CC" />
          ) : (
            <Ionicons name="play-skip-forward" size={18} color="#E5E7EB" />
          )}
        </TouchableOpacity>

        <TouchableOpacity
          onPress={cycleRepeatMode}
          style={[styles.ctrlBtn, repeatMode !== 'off' && styles.ctrlBtnActive]}
          accessibilityLabel="Bucle"
        >
          <View style={styles.repeatWrap}>
            <Ionicons
              name="repeat"
              size={16}
              color={repeatMode !== 'off' ? '#00E5CC' : '#6B7280'}
            />
            {repeatMode === 'one' && <Text style={styles.repeatOneBadge}>1</Text>}
          </View>
        </TouchableOpacity>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  container: {
    backgroundColor: '#0C0E14',
    borderTopWidth: 1,
    borderBottomWidth: 1,
    borderColor: '#1E2230',
    paddingHorizontal: 14,
    paddingVertical: 10,
  },
  topRow: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
  },
  providerBadge: {
    width: 28,
    height: 28,
    borderRadius: 14,
    borderWidth: 1,
    backgroundColor: 'rgba(255,255,255,0.04)',
    alignItems: 'center',
    justifyContent: 'center',
  },
  meta: {
    flex: 1,
  },
  title: {
    color: '#F3F4F6',
    fontSize: 13,
    fontWeight: '700',
  },
  subtitle: {
    color: '#9CA3AF',
    fontSize: 11,
    marginTop: 1,
  },
  iconBtn: {
    padding: 4,
  },
  controlsRow: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-around',
    marginTop: 8,
  },
  ctrlBtn: {
    padding: 6,
    borderRadius: 16,
  },
  ctrlBtnActive: {
    backgroundColor: 'rgba(0, 229, 204, 0.12)',
  },
  playBtn: {
    width: 34,
    height: 34,
    borderRadius: 17,
    alignItems: 'center',
    justifyContent: 'center',
  },
  repeatWrap: {
    flexDirection: 'row',
    alignItems: 'center',
  },
  repeatOneBadge: {
    color: '#00E5CC',
    fontSize: 9,
    fontWeight: '900',
    marginLeft: 1,
  },
});
