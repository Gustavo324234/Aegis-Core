import React, { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import { Chrome, Music2, CheckCircle, Unplug, Loader2, RefreshCw, Copy, Check, ChevronDown, ChevronUp, AlertCircle, Key } from 'lucide-react';
import { OAuthProviderStatus, getApiBase } from './types';

export const OAuthProvidersSection: React.FC<{
  tenantId: string;
  sessionKey: string;
}> = ({ tenantId, sessionKey }) => {
  const apiBase = useMemo(() => getApiBase(), []);
  const defaultRedirectUri = useMemo(() => {
    if (typeof window === 'undefined') return '/api/oauth/google/callback';
    return `${window.location.origin}${apiBase}/api/oauth/google/callback`;
  }, [apiBase]);
  const defaultSpotifyRedirectUri = useMemo(() => {
    if (typeof window === 'undefined') return 'http://127.0.0.1:8090/api/oauth/spotify/callback';
    const origin = window.location.origin.replace(/^http:\/\/localhost(?=(:|\/|$))/, 'http://127.0.0.1');
    return `${origin}${apiBase}/api/oauth/spotify/callback`;
  }, [apiBase]);

  const headers = useMemo(
    () => ({
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    }),
    [tenantId, sessionKey],
  );

  // OAuth state
  const [oauthStatus, setOauthStatus] = useState<Record<string, OAuthProviderStatus>>({});
  const [isLoadingOAuth, setIsLoadingOAuth] = useState(true);
  const [oauthBanner, setOauthBanner] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);
  const [showGoogleConfig, setShowGoogleConfig] = useState(false);
  const [clientIdInput, setClientIdInput] = useState('');
  const [clientSecretInput, setClientSecretInput] = useState('');
  const [redirectUriInput, setRedirectUriInput] = useState('');
  const [includeExtraScopes, setIncludeExtraScopes] = useState(false);
  const [savingGoogleConfig, setSavingGoogleConfig] = useState(false);
  const [startingGoogleOAuth, setStartingGoogleOAuth] = useState(false);
  const [startingSpotifyOAuth, setStartingSpotifyOAuth] = useState(false);
  const [showSpotifyConfig, setShowSpotifyConfig] = useState(false);
  const [spotifyClientIdInput, setSpotifyClientIdInput] = useState('');
  const [spotifyRedirectUriInput, setSpotifyRedirectUriInput] = useState('');
  const [savingSpotifyConfig, setSavingSpotifyConfig] = useState(false);
  const [copiedSpotifyRedirect, setCopiedSpotifyRedirect] = useState(false);
  const [fallbackAuthUrl, setFallbackAuthUrl] = useState<string | null>(null);
  const [copiedRedirect, setCopiedRedirect] = useState(false);
  const googleConfigInitRef = useRef(false);
  const oauthPopupTimerRef = useRef<number | null>(null);


  const fetchOAuthStatus = useCallback(async () => {
    try {
      const res = await fetch(`${apiBase}/api/oauth/status`, { headers });
      if (res.ok) {
        const data: Record<string, OAuthProviderStatus> = await res.json();
        setOauthStatus(data);
        const g = data.google;
        if (g && !googleConfigInitRef.current) {
          setClientIdInput(g.client_id || '');
          setRedirectUriInput(g.redirect_uri || '');
          if (!g.client_configured && !g.connected) {
            setShowGoogleConfig(true);
          }
          googleConfigInitRef.current = true;
        }
        const sp = data.spotify;
        if (sp) {
          setSpotifyClientIdInput((prev) => prev || sp.client_id || '');
          setSpotifyRedirectUriInput((prev) => prev || sp.redirect_uri || '');
        }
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
      const payload = event.data;
      if (!payload || typeof payload !== 'object') return;
      if (payload.type !== 'aegis-oauth-complete') return;

      if (oauthPopupTimerRef.current) {
        window.clearInterval(oauthPopupTimerRef.current);
        oauthPopupTimerRef.current = null;
      }
      setStartingGoogleOAuth(false);
      setStartingSpotifyOAuth(false);
      setFallbackAuthUrl(null);
      if (payload.success) {
        setOauthBanner({
          type: 'ok',
          text: payload.email
            ? `Google conectado como ${payload.email}.`
            : 'Google conectado correctamente.',
        });
      } else {
        const errDetail = payload.error || payload.message;
        setOauthBanner({
          type: 'err',
          text: errDetail
            ? `Error de Google OAuth: ${errDetail}`
            : 'No se pudo completar la conexión con Google.',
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

  const effectiveRedirectUri = redirectUriInput.trim() || oauthStatus.google?.redirect_uri || defaultRedirectUri;

  const handleCopyRedirect = async () => {
    try {
      await navigator.clipboard.writeText(effectiveRedirectUri);
      setCopiedRedirect(true);
      window.setTimeout(() => setCopiedRedirect(false), 1800);
    } catch {
      // Clipboard might be unavailable in insecure context
    }
  };

  const handleSaveGoogleConfig = async () => {
    const trimmedId = clientIdInput.trim();
    if (!trimmedId) {
      setOauthBanner({ type: 'err', text: 'Ingresá un Client ID de Google OAuth válido.' });
      return;
    }
    setSavingGoogleConfig(true);
    setOauthBanner(null);
    try {
      const body: Record<string, unknown> = {
        client_id: trimmedId,
      };
      if (clientSecretInput.trim()) {
        body.client_secret = clientSecretInput.trim();
      }
      if (redirectUriInput.trim()) {
        body.redirect_uri = redirectUriInput.trim();
      }
      const res = await fetch(`${apiBase}/api/oauth/google/config`, {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      setClientSecretInput('');
      setOauthBanner({ type: 'ok', text: 'Credenciales de Google OAuth guardadas.' });
      await fetchOAuthStatus();
    } catch (err) {
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : 'Error guardando la configuración de Google OAuth.',
      });
    } finally {
      setSavingGoogleConfig(false);
    }
  };

  const handleClearGoogleConfig = async () => {
    setSavingGoogleConfig(true);
    setOauthBanner(null);
    try {
      const res = await fetch(`${apiBase}/api/oauth/google/config`, {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json' },
        body: JSON.stringify({ client_id: '', clear: true }),
      });
      if (!res.ok) {
        const data = await res.json().catch(() => ({}));
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      setClientIdInput('');
      setClientSecretInput('');
      setRedirectUriInput('');
      setOauthBanner({ type: 'ok', text: 'Configuración de Google OAuth limpiada.' });
      await fetchOAuthStatus();
    } catch (err) {
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : 'Error limpiando la configuración.',
      });
    } finally {
      setSavingGoogleConfig(false);
    }
  };

  const handleConnectGoogle = async () => {
    setStartingGoogleOAuth(true);
    setOauthBanner(null);
    setFallbackAuthUrl(null);
    try {
      const res = await fetch(`${apiBase}/api/oauth/google/start`, {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json' },
        body: JSON.stringify({
          redirect_uri: effectiveRedirectUri,
          include_extra_scopes: includeExtraScopes,
        }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      const authUrl: string = data.auth_url;
      const popup = window.open(
        authUrl,
        'aegis-google-oauth',
        'width=540,height=680,menubar=no,toolbar=no,location=yes',
      );
      if (!popup) {
        setFallbackAuthUrl(authUrl);
        setStartingGoogleOAuth(false);
        setOauthBanner({
          type: 'err',
          text: 'El navegador bloqueó la ventana emergente. Abrí el enlace manual abajo para autorizar Google.',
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
          setStartingGoogleOAuth(false);
        }
      }, 1500);
    } catch (err) {
      setStartingGoogleOAuth(false);
      setShowGoogleConfig(true);
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : 'No se pudo iniciar Google OAuth.',
      });
    }
  };

  const effectiveSpotifyRedirectUri =
    spotifyRedirectUriInput.trim() || oauthStatus.spotify?.redirect_uri || defaultSpotifyRedirectUri;

  const handleCopySpotifyRedirect = async () => {
    try {
      await navigator.clipboard.writeText(effectiveSpotifyRedirectUri);
      setCopiedSpotifyRedirect(true);
      setTimeout(() => setCopiedSpotifyRedirect(false), 1800);
    } catch {
      // Clipboard API may be unavailable on plain HTTP LAN origins
    }
  };

  const handleSaveSpotifyConfig = async () => {
    setSavingSpotifyConfig(true);
    setOauthBanner(null);
    try {
      const clientId = spotifyClientIdInput.trim() || oauthStatus.spotify?.client_id || '';
      const res = await fetch(`${apiBase}/api/oauth/spotify/config`, {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json' },
        body: JSON.stringify({
          client_id: clientId,
          redirect_uri: spotifyRedirectUriInput.trim() || null,
        }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      await fetchOAuthStatus();
      setOauthBanner({ type: 'ok', text: 'Configuración de Spotify OAuth guardada.' });
    } catch (err) {
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : 'Error guardando la configuración de Spotify OAuth.',
      });
    } finally {
      setSavingSpotifyConfig(false);
    }
  };

  const handleConnectSpotify = async () => {
    setStartingSpotifyOAuth(true);
    setOauthBanner(null);
    setFallbackAuthUrl(null);
    try {
      const res = await fetch(`${apiBase}/api/oauth/spotify/start`, {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json' },
        body: JSON.stringify({
          redirect_uri: effectiveSpotifyRedirectUri,
        }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      const authUrl: string = data.auth_url;
      const popup = window.open(
        authUrl,
        'aegis-spotify-oauth',
        'width=540,height=680,menubar=no,toolbar=no,location=yes',
      );
      if (!popup) {
        setFallbackAuthUrl(authUrl);
        setStartingSpotifyOAuth(false);
        setOauthBanner({
          type: 'err',
          text: 'El navegador bloqueó la ventana emergente. Abrí el enlace manual abajo para autorizar Spotify.',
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
          setStartingSpotifyOAuth(false);
        }
      }, 1500);
    } catch (err) {
      setStartingSpotifyOAuth(false);
      setOauthBanner({
        type: 'err',
        text: err instanceof Error ? err.message : 'No se pudo iniciar Spotify OAuth.',
      });
    }
  };

  const handleDisconnectOAuth = async (provider: string, clearClient = false) => {
    setOauthBanner(null);
    try {
      const suffix = clearClient ? '?clear_client=true' : '';
      const res = await fetch(`${apiBase}/api/oauth/${provider}${suffix}`, {
        method: 'DELETE',
        headers,
      });
      if (!res.ok) {
        const data = await res.json().catch(() => ({}));
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      if (clearClient) {
        setClientIdInput('');
        setClientSecretInput('');
        setRedirectUriInput('');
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
            Conectá Google Calendar directamente desde la web reutilizando el OAuth Client de Orion Creative (o uno propio).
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
              Abrir autorización de Google en una nueva pestaña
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
                        Google Calendar &amp; Workspace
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
                        ? google.email || 'Cuenta vinculada (token activo con refresh automático)'
                        : google?.client_configured
                        ? 'OAuth Client listo para conectar'
                        : 'Falta configurar Client ID / Client Secret (o usar el de Orion Creative)'}
                    </p>
                  </div>
                </div>

                <div className="flex items-center gap-2 flex-wrap">
                  <button
                    type="button"
                    onClick={() => setShowGoogleConfig((v) => !v)}
                    className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-mono text-white/70 transition-colors"
                  >
                    <Key className="w-3.5 h-3.5 text-aegis-cyan" />
                    OAuth Client
                    {showGoogleConfig ? <ChevronUp className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                  </button>

                  {google?.connected ? (
                    <>
                      <button
                        type="button"
                        onClick={handleConnectGoogle}
                        disabled={startingGoogleOAuth}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-aegis-cyan/10 hover:bg-aegis-cyan/20 border border-aegis-cyan/30 text-[11px] font-mono text-aegis-cyan transition-colors disabled:opacity-50"
                      >
                        {startingGoogleOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <RefreshCw className="w-3.5 h-3.5" />}
                        Reautorizar
                      </button>
                      <button
                        type="button"
                        onClick={() => handleDisconnectOAuth('google', false)}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 text-[11px] font-mono text-red-400 transition-colors"
                      >
                        <Unplug className="w-3.5 h-3.5" />
                        Desconectar
                      </button>
                    </>
                  ) : google?.client_configured ? (
                    <button
                      type="button"
                      onClick={handleConnectGoogle}
                      disabled={startingGoogleOAuth}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-aegis-cyan text-black font-bold text-[11px] font-mono hover:opacity-90 transition-opacity disabled:opacity-40"
                    >
                      {startingGoogleOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Chrome className="w-3.5 h-3.5" />}
                      Conectar Google
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setShowGoogleConfig(true)}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-aegis-cyan/15 hover:bg-aegis-cyan/25 border border-aegis-cyan/40 text-aegis-cyan font-bold text-[11px] font-mono transition-colors"
                    >
                      <Key className="w-3.5 h-3.5" />
                      Configurar Google
                    </button>
                  )}
                </div>
              </div>

              {google?.connected && google.scope && (
                <div className="text-[10px] font-mono text-white/35 break-all bg-black/30 px-2.5 py-1.5 rounded-lg border border-white/5">
                  Scopes: {google.scope}
                </div>
              )}

              {showGoogleConfig && (
                <div className="pt-3 border-t border-white/10 space-y-3">
                  <div className="p-3 rounded-xl bg-black/40 border border-white/10 space-y-2">
                    <p className="text-[11px] font-mono text-white/60 leading-relaxed">
                      Podés reutilizar el mismo <strong className="text-white/90">Google OAuth Client</strong> de Orion Creative o crear uno aparte. Solo tenés que agregar esta URI de redirección autorizada en Google Cloud Console:
                    </p>
                    <div className="flex items-center gap-2">
                      <code className="flex-1 text-[11px] font-mono text-aegis-cyan bg-black/60 border border-white/10 rounded-lg px-2.5 py-1.5 break-all">
                        {effectiveRedirectUri}
                      </code>
                      <button
                        type="button"
                        onClick={handleCopyRedirect}
                        className="px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-mono text-white/80 flex items-center gap-1 shrink-0"
                      >
                        {copiedRedirect ? <Check className="w-3.5 h-3.5 text-green-400" /> : <Copy className="w-3.5 h-3.5" />}
                        {copiedRedirect ? 'Copiado' : 'Copiar'}
                      </button>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div>
                      <label className="block text-[10px] font-mono uppercase tracking-wider text-white/40 mb-1">
                        Client ID
                      </label>
                      <input
                        type="text"
                        value={clientIdInput}
                        onChange={(e) => setClientIdInput(e.target.value)}
                        placeholder="1234567890-abc.apps.googleusercontent.com"
                        className="w-full px-3 py-2 rounded-lg bg-black/50 border border-white/10 text-xs font-mono text-white placeholder:text-white/25 focus:outline-none focus:border-aegis-cyan/60"
                      />
                    </div>
                    <div>
                      <label className="block text-[10px] font-mono uppercase tracking-wider text-white/40 mb-1">
                        Client Secret {google?.has_client_secret ? '(ya guardado)' : ''}
                      </label>
                      <input
                        type="password"
                        value={clientSecretInput}
                        onChange={(e) => setClientSecretInput(e.target.value)}
                        placeholder={
                          google?.has_client_secret
                            ? 'Guardado — dejá vacío para conservar'
                            : 'GOCSPX-...'
                        }
                        className="w-full px-3 py-2 rounded-lg bg-black/50 border border-white/10 text-xs font-mono text-white placeholder:text-white/25 focus:outline-none focus:border-aegis-cyan/60"
                      />
                    </div>
                  </div>

                  <div>
                    <label className="block text-[10px] font-mono uppercase tracking-wider text-white/40 mb-1">
                      Redirect URI personalizada (opcional)
                    </label>
                    <input
                      type="text"
                      value={redirectUriInput}
                      onChange={(e) => setRedirectUriInput(e.target.value)}
                      placeholder={defaultRedirectUri}
                      className="w-full px-3 py-2 rounded-lg bg-black/50 border border-white/10 text-xs font-mono text-white placeholder:text-white/25 focus:outline-none focus:border-aegis-cyan/60"
                    />
                  </div>

                  <label className="flex items-start gap-2 text-[11px] font-mono text-white/60 cursor-pointer select-none">
                    <input
                      type="checkbox"
                      checked={includeExtraScopes}
                      onChange={(e) => setIncludeExtraScopes(e.target.checked)}
                      className="mt-0.5 rounded border-white/20 bg-black/60 text-aegis-cyan focus:ring-aegis-cyan"
                    />
                    <span>
                      Incluir también permisos de Gmail, Drive y YouTube (dejalo desmarcado para Calendar-only si el OAuth Client está en modo prueba).
                    </span>
                  </label>

                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    {google?.client_configured ? (
                      <button
                        type="button"
                        onClick={handleClearGoogleConfig}
                        disabled={savingGoogleConfig}
                        className="px-3 py-1.5 rounded-lg bg-white/5 hover:bg-red-500/10 border border-white/10 hover:border-red-500/30 text-[11px] font-mono text-white/60 hover:text-red-300 transition-colors"
                      >
                        Borrar credenciales guardadas
                      </button>
                    ) : (
                      <span />
                    )}
                    <button
                      type="button"
                      onClick={handleSaveGoogleConfig}
                      disabled={savingGoogleConfig}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/10 hover:bg-white/15 border border-white/20 text-[11px] font-mono font-bold text-white transition-colors disabled:opacity-50"
                    >
                      {savingGoogleConfig && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                      Guardar Client ID / Secret
                    </button>
                  </div>
                </div>
              )}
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
                        : 'Listo para vincular vía OAuth PKCE desde Web o App Móvil'}
                    </p>
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0 flex-wrap">
                  <button
                    type="button"
                    onClick={() => setShowSpotifyConfig((v) => !v)}
                    className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-mono text-white/70 transition-colors"
                  >
                    <Key className="w-3.5 h-3.5 text-green-400" />
                    Redirect URI
                    {showSpotifyConfig ? <ChevronUp className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                  </button>
                  {spotify?.connected ? (
                    <>
                      <button
                        type="button"
                        onClick={handleConnectSpotify}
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
                      onClick={handleConnectSpotify}
                      disabled={startingSpotifyOAuth}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-green-500 text-black font-bold text-[11px] font-mono hover:opacity-90 transition-opacity disabled:opacity-40"
                    >
                      {startingSpotifyOAuth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Music2 className="w-3.5 h-3.5" />}
                      Conectar Spotify
                    </button>
                  )}
                </div>
              </div>

              {showSpotifyConfig && (
                <div className="pt-3 border-t border-white/10 space-y-3">
                  <div className="p-3 rounded-xl bg-black/40 border border-white/10 space-y-2">
                    <p className="text-[11px] font-mono text-white/60 leading-relaxed">
                      Spotify exige <code className="text-white">127.0.0.1</code> (no <code className="text-white">localhost</code>). Agregá exactamente esta Redirect URI en tu Spotify Developer Dashboard:
                    </p>
                    <div className="flex items-center gap-2">
                      <code className="flex-1 text-[11px] font-mono text-green-400 bg-black/60 border border-white/10 rounded-lg px-2.5 py-1.5 break-all">
                        {effectiveSpotifyRedirectUri}
                      </code>
                      <button
                        type="button"
                        onClick={handleCopySpotifyRedirect}
                        className="px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-mono text-white/80 flex items-center gap-1 shrink-0"
                      >
                        {copiedSpotifyRedirect ? <Check className="w-3.5 h-3.5 text-green-400" /> : <Copy className="w-3.5 h-3.5" />}
                        {copiedSpotifyRedirect ? 'Copiado' : 'Copiar'}
                      </button>
                    </div>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="space-y-1">
                      <label className="text-[11px] font-mono text-white/60">Client ID (opcional, sobrescribe el default)</label>
                      <input
                        type="text"
                        value={spotifyClientIdInput}
                        onChange={(e) => setSpotifyClientIdInput(e.target.value)}
                        placeholder={oauthStatus.spotify?.client_id || 'Spotify Client ID'}
                        className="w-full bg-black/50 border border-white/15 rounded-lg px-3 py-2 text-xs font-mono text-white placeholder:text-white/25 focus:outline-none focus:border-green-400/50"
                      />
                    </div>
                    <div className="space-y-1">
                      <label className="text-[11px] font-mono text-white/60">Redirect URI personalizada</label>
                      <input
                        type="text"
                        value={spotifyRedirectUriInput}
                        onChange={(e) => setSpotifyRedirectUriInput(e.target.value)}
                        placeholder={defaultSpotifyRedirectUri}
                        className="w-full bg-black/50 border border-white/15 rounded-lg px-3 py-2 text-xs font-mono text-white placeholder:text-white/25 focus:outline-none focus:border-green-400/50"
                      />
                    </div>
                  </div>
                  <div className="flex justify-end">
                    <button
                      type="button"
                      onClick={handleSaveSpotifyConfig}
                      disabled={savingSpotifyConfig}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-green-500 text-black font-bold text-[11px] font-mono hover:opacity-90 transition-opacity disabled:opacity-50"
                    >
                      {savingSpotifyConfig && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                      Guardar configuración
                    </button>
                  </div>
                </div>
              )}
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
