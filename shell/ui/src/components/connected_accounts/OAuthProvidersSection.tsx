import React, { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import { Chrome, Music2, CheckCircle, Unplug, Loader2, RefreshCw, AlertCircle } from 'lucide-react';
import { isSafeHttpUrl } from '../../utils/safeUrl';
import { OAuthProviderStatus, getApiBase } from './types';

export const OAuthProvidersSection: React.FC<{
  tenantId: string;
  sessionKey: string;
}> = ({ tenantId, sessionKey }) => {
  const apiBase = useMemo(() => getApiBase(), []);

  const headers = useMemo(
    () => ({
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    }),
    [tenantId, sessionKey],
  );

  const [oauthStatus, setOauthStatus] = useState<Record<string, OAuthProviderStatus>>({});
  const [isLoadingOAuth, setIsLoadingOAuth] = useState(true);
  const [oauthBanner, setOauthBanner] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);
  const [startingGoogleOAuth, setStartingGoogleOAuth] = useState(false);
  const [startingSpotifyOAuth, setStartingSpotifyOAuth] = useState(false);
  const [fallbackAuthUrl, setFallbackAuthUrl] = useState<string | null>(null);
  const oauthPopupTimerRef = useRef<number | null>(null);
  const oauthPopupRef = useRef<Window | null>(null);
  const oauthExpectedOriginRef = useRef<string | null>(null);

  const fetchOAuthStatus = useCallback(async () => {
    try {
      const res = await fetch(`${apiBase}/api/oauth/status`, { headers });
      if (res.ok) {
        const data: Record<string, OAuthProviderStatus> = await res.json();
        setOauthStatus(data);
      }
    } catch {
      // Ignore transient network errors
    } finally {
      setIsLoadingOAuth(false);
    }
  }, [apiBase, headers]);

  useEffect(() => {
    fetchOAuthStatus();
  }, [fetchOAuthStatus]);

  // Listen for OAuth popup postMessage completion
  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const samePopup = Boolean(oauthPopupRef.current && event.source === oauthPopupRef.current);
      const allowedOrigin =
        event.origin === window.location.origin ||
        (oauthExpectedOriginRef.current !== null && event.origin === oauthExpectedOriginRef.current);
      if (!samePopup && !allowedOrigin) return;
      const payload = event.data;
      if (!payload || typeof payload !== 'object') return;
      if (payload.type !== 'aegis-oauth-complete') return;

      oauthPopupRef.current = null;
      if (oauthPopupTimerRef.current) {
        window.clearInterval(oauthPopupTimerRef.current);
        oauthPopupTimerRef.current = null;
      }
      setStartingGoogleOAuth(false);
      setStartingSpotifyOAuth(false);
      setFallbackAuthUrl(null);
      const providerLabel = payload.provider === 'spotify' ? 'Spotify' : 'Google';
      if (payload.success) {
        setOauthBanner({
          type: 'ok',
          text: payload.email
            ? `${providerLabel} conectado como ${payload.email}.`
            : `${providerLabel} conectado correctamente.`,
        });
      } else {
        const errDetail = payload.error || payload.message;
        setOauthBanner({
          type: 'err',
          text: errDetail
            ? `Error de ${providerLabel} OAuth: ${errDetail}`
            : `No se pudo completar la conexión con ${providerLabel}.`,
        });
      }
      fetchOAuthStatus();
    };
    window.addEventListener('message', onMessage);
    return () => {
      window.removeEventListener('message', onMessage);
      if (oauthPopupTimerRef.current) {
        window.clearInterval(oauthPopupTimerRef.current);
      }
    };
  }, [fetchOAuthStatus]);

  const startOAuthFlow = async (provider: 'google' | 'spotify') => {
    const setStarting = provider === 'google' ? setStartingGoogleOAuth : setStartingSpotifyOAuth;
    const label = provider === 'google' ? 'Google' : 'Spotify';
    setStarting(true);
    setOauthBanner(null);
    setFallbackAuthUrl(null);
    try {
      const body = provider === 'google' ? { include_extra_scopes: true } : {};
      const res = await fetch(`${apiBase}/api/oauth/${provider}/start`, {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      const authUrl = isSafeHttpUrl(data.auth_url);
      if (!authUrl) {
        throw new Error('URL de autorización OAuth inválida o no segura.');
      }
      try {
        oauthExpectedOriginRef.current = new URL(apiBase || window.location.origin).origin;
      } catch {
        oauthExpectedOriginRef.current = window.location.origin;
      }
      const popup = window.open(
        authUrl,
        `aegis-${provider}-oauth`,
        'width=540,height=680,menubar=no,toolbar=no,location=yes',
      );
      oauthPopupRef.current = popup;
      if (!popup) {
        setFallbackAuthUrl(authUrl);
        setStarting(false);
        setOauthBanner({
          type: 'err',
          text: `El navegador bloqueó la ventana emergente. Abrí el enlace manual abajo para autorizar ${label}.`,
        });
        return;
      }

      if (oauthPopupTimerRef.current) {
        window.clearInterval(oauthPopupTimerRef.current);
      }
      oauthPopupTimerRef.current = window.setInterval(() => {
        fetchOAuthStatus();
        if (popup.closed) {
          if (oauthPopupTimerRef.current) {
            window.clearInterval(oauthPopupTimerRef.current);
            oauthPopupTimerRef.current = null;
          }
          setStarting(false);
        }
      }, 1500);
    } catch (err) {
      setStarting(false);
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : `No se pudo iniciar ${label} OAuth.`,
      });
    }
  };

  const handleDisconnectOAuth = async (provider: 'google' | 'spotify') => {
    setOauthBanner(null);
    try {
      const res = await fetch(`${apiBase}/api/oauth/${provider}`, {
        method: 'DELETE',
        headers,
      });
      if (!res.ok) {
        const data = await res.json().catch(() => ({}));
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      setOauthBanner({
        type: 'ok',
        text: provider === 'google' ? 'Cuenta de Google desconectada.' : 'Cuenta de Spotify desconectada.',
      });
      await fetchOAuthStatus();
    } catch (err) {
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : 'No se pudo desconectar la cuenta.',
      });
    }
  };

  const google = oauthStatus.google;
  const spotify = oauthStatus.spotify;

  return (
      <div className="space-y-3">
        <div>
          <h3 className="text-xs font-mono font-bold uppercase tracking-widest text-white/80">
            Cuentas OAuth conectadas
          </h3>
          <p className="text-[11px] font-mono text-white/40 mt-1">
            Conectá Google y Spotify en un clic a través de Orion ID.
          </p>
        </div>

        {oauthBanner && (
          <div
            className={`p-3 rounded-xl border text-xs font-mono flex items-start gap-2 ${
              oauthBanner.type === 'ok'
                ? 'bg-green-500/10 border-green-500/30 text-green-300'
                : 'bg-red-500/10 border-red-500/30 text-red-300'
            }`}
          >
            {oauthBanner.type === 'ok' ? (
              <CheckCircle className="w-4 h-4 shrink-0 mt-0.5" />
            ) : (
              <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
            )}
            <span className="flex-1 break-words">{oauthBanner.text}</span>
          </div>
        )}

        {fallbackAuthUrl && (
          <div className="p-3 rounded-xl border border-aegis-cyan/30 bg-aegis-cyan/5 text-xs font-mono">
            <a
              href={fallbackAuthUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="text-aegis-cyan underline break-all"
            >
              Abrir autorización en una nueva pestaña
            </a>
          </div>
        )}

        {isLoadingOAuth ? (
          <div className="flex items-center justify-center py-6">
            <Loader2 className="w-5 h-5 animate-spin text-aegis-cyan" />
          </div>
        ) : (
          <div className="space-y-3">
            {/* Google Card */}
            <div className="p-4 bg-white/[0.03] border border-white/10 rounded-xl space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-3 min-w-0">
                  <div className="p-2 rounded-lg bg-white/5 shrink-0">
                    <Chrome className="w-5 h-5 text-blue-400" />
                  </div>
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="text-sm font-mono font-bold text-white/90">
                        Google Workspace &amp; YouTube
                      </span>
                      {google?.connected ? (
                        <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[10px] font-mono bg-green-500/10 border border-green-500/30 text-green-400">
                          <CheckCircle className="w-3 h-3" />
                          Conectado
                        </span>
                      ) : (
                        <span className="px-2 py-0.5 rounded text-[10px] font-mono bg-white/5 border border-white/10 text-white/40">
                          Desconectado
                        </span>
                      )}
                    </div>
                    <p className="text-[11px] font-mono text-white/40 truncate mt-0.5">
                      {google?.connected
                        ? google.email || 'Cuenta vinculada (Calendar, Gmail, Drive y YouTube)'
                        : 'Calendar, Gmail, Drive y YouTube vía Orion ID'}
                    </p>
                  </div>
                </div>

                <div className="flex items-center gap-2 flex-wrap">
                  {google?.connected ? (
                    <>
                      <button
                        type="button"
                        onClick={() => startOAuthFlow('google')}
                        disabled={startingGoogleOAuth}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-aegis-cyan/10 hover:bg-aegis-cyan/20 border border-aegis-cyan/30 text-[11px] font-mono text-aegis-cyan transition-colors disabled:opacity-50"
                      >
                        {startingGoogleOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <RefreshCw className="w-3.5 h-3.5" />}
                        Reautorizar
                      </button>
                      <button
                        type="button"
                        onClick={() => handleDisconnectOAuth('google')}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 text-[11px] font-mono text-red-400 transition-colors"
                      >
                        <Unplug className="w-3.5 h-3.5" />
                        Desconectar
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => startOAuthFlow('google')}
                      disabled={startingGoogleOAuth}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-aegis-cyan text-black font-bold text-[11px] font-mono hover:opacity-90 transition-opacity disabled:opacity-40"
                    >
                      {startingGoogleOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Chrome className="w-3.5 h-3.5" />}
                      Conectar Google
                    </button>
                  )}
                </div>
              </div>
            </div>

            {/* Spotify Card */}
            <div className="p-4 bg-white/[0.03] border border-white/10 rounded-xl space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-3 min-w-0">
                  <div className="p-2 rounded-lg bg-white/5 shrink-0">
                    <Music2 className="w-5 h-5 text-green-400" />
                  </div>
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 flex-wrap">
                      <p className="text-sm font-mono font-bold text-white/90">Spotify</p>
                      {spotify?.connected ? (
                        <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[10px] font-mono bg-green-500/10 border border-green-500/30 text-green-400">
                          <CheckCircle className="w-3 h-3" />
                          Conectado
                        </span>
                      ) : (
                        <span className="px-2 py-0.5 rounded text-[10px] font-mono bg-white/5 border border-white/10 text-white/40">
                          Desconectado
                        </span>
                      )}
                    </div>
                    <p className="text-[11px] font-mono text-white/40 truncate mt-0.5">
                      {spotify?.connected
                        ? spotify.email || 'Cuenta vinculada (PKCE activo)'
                        : 'Listo para vincular vía Orion ID'}
                    </p>
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0 flex-wrap">
                  {spotify?.connected ? (
                    <>
                      <button
                        type="button"
                        onClick={() => startOAuthFlow('spotify')}
                        disabled={startingSpotifyOAuth}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-green-500/10 hover:bg-green-500/20 border border-green-500/30 text-[11px] font-mono text-green-300 transition-colors disabled:opacity-50"
                      >
                        {startingSpotifyOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <RefreshCw className="w-3.5 h-3.5" />}
                        Reautorizar
                      </button>
                      <button
                        type="button"
                        onClick={() => handleDisconnectOAuth('spotify')}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 text-[11px] font-mono text-red-400 transition-colors"
                        title="Desconectar Spotify"
                      >
                        <Unplug className="w-3.5 h-3.5" />
                        Desconectar
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => startOAuthFlow('spotify')}
                      disabled={startingSpotifyOAuth}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-green-500 text-black font-bold text-[11px] font-mono hover:opacity-90 transition-opacity disabled:opacity-40"
                    >
                      {startingSpotifyOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Music2 className="w-3.5 h-3.5" />}
                      Conectar Spotify
                    </button>
                  )}
                </div>
              </div>
            </div>

            {typeof window !== 'undefined' &&
              window.location.protocol === 'http:' &&
              /^(192\.168\.|10\.|172\.(1[6-9]|2\d|3[01])\.)/.test(window.location.hostname) && (
                <div className="p-3 rounded-xl bg-amber-500/10 border border-amber-500/25 text-[11px] font-mono text-amber-200/90 leading-relaxed">
                  <strong>Nota sobre IP LAN HTTP:</strong> Google OAuth rechaza Redirect URIs con IPs privadas en HTTP. Si estás en el navegador del celular, vinculá Google desde{' '}
                  <code className="text-white">http://localhost:8090</code> en tu PC o usá el botón nativo en la app móvil.
                </div>
              )}
          </div>
        )}
      </div>
  );
};
