import React, { useEffect, useState } from 'react';
import { Shield, Loader2, CheckCircle2, AlertCircle, User, Lock } from 'lucide-react';
import { useTranslation } from '../i18n';

interface InviteAcceptScreenProps {
    token: string;
    onDone: (createdUsername?: string) => void;
}

interface InviteStatus {
    valid: boolean;
    expires_at?: string;
    daily_global_quota?: number;
}

export const InviteAcceptScreen: React.FC<InviteAcceptScreenProps> = ({ token, onDone }) => {
    const { lang } = useTranslation();
    const isEs = lang === 'es';
    const [checking, setChecking] = useState(true);
    const [status, setStatus] = useState<InviteStatus | null>(null);
    const [username, setUsername] = useState('');
    const [passphrase, setPassphrase] = useState('');
    const [submitting, setSubmitting] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [createdUser, setCreatedUser] = useState<string | null>(null);

    useEffect(() => {
        let active = true;
        fetch(`/api/auth/invite/${encodeURIComponent(token)}`)
            .then((r) => (r.ok ? r.json() : { valid: false }))
            .then((data: InviteStatus) => {
                if (!active) return;
                setStatus(data);
                setChecking(false);
            })
            .catch(() => {
                if (!active) return;
                setStatus({ valid: false });
                setChecking(false);
            });
        return () => {
            active = false;
        };
    }, [token]);

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        setError(null);
        const cleanUser = username.trim().toLowerCase();
        if (cleanUser.length < 2) {
            setError(isEs ? 'El usuario debe tener al menos 2 caracteres.' : 'Username must be at least 2 characters.');
            return;
        }
        if (passphrase.length < 6) {
            setError(isEs ? 'La contraseña debe tener al menos 6 caracteres.' : 'Password must be at least 6 characters.');
            return;
        }
        setSubmitting(true);
        try {
            const res = await fetch(`/api/auth/invite/${encodeURIComponent(token)}/accept`, {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ username: cleanUser, passphrase }),
            });
            const data = (await res.json().catch(() => ({}))) as { error?: string; tenant_id?: string };
            if (!res.ok) {
                throw new Error(data.error || (isEs ? 'No se pudo crear la cuenta.' : 'Could not create account.'));
            }
            setCreatedUser(data.tenant_id || cleanUser);
        } catch (err: unknown) {
            setError(err instanceof Error ? err.message : String(err));
        } finally {
            setSubmitting(false);
        }
    };

    return (
        <div className="min-h-screen bg-black text-white flex items-center justify-center p-4">
            <div className="w-full max-w-md glass border border-white/10 rounded-2xl p-8 space-y-6">
                <div className="flex flex-col items-center text-center gap-2">
                    <Shield className="w-10 h-10 text-aegis-cyan" />
                    <h1 className="text-xl font-bold tracking-wide">
                        {isEs ? 'Invitación a Aegis OS' : 'Aegis OS Invite'}
                    </h1>
                </div>

                {checking ? (
                    <div className="flex items-center justify-center gap-2 text-white/60 text-sm py-6">
                        <Loader2 className="w-4 h-4 animate-spin" />
                        <span>{isEs ? 'Validando invitación...' : 'Validating invite...'}</span>
                    </div>
                ) : createdUser ? (
                    <div className="space-y-4 text-center">
                        <CheckCircle2 className="w-10 h-10 text-emerald-400 mx-auto" />
                        <p className="text-sm text-white/80">
                            {isEs
                                ? `Tu cuenta "${createdUser}" ya está lista con su enclave cifrado.`
                                : `Your account "${createdUser}" is ready with its encrypted enclave.`}
                        </p>
                        <button
                            onClick={() => onDone(createdUser)}
                            className="w-full py-2.5 rounded-xl bg-aegis-cyan/20 border border-aegis-cyan/40 text-aegis-cyan font-semibold text-sm hover:bg-aegis-cyan/30 transition-colors"
                        >
                            {isEs ? 'Ir al inicio de sesión' : 'Go to sign in'}
                        </button>
                    </div>
                ) : !status?.valid ? (
                    <div className="space-y-4 text-center">
                        <AlertCircle className="w-10 h-10 text-red-400 mx-auto" />
                        <p className="text-sm text-white/70">
                            {isEs
                                ? 'Este enlace de invitación no es válido, expiró o ya fue utilizado.'
                                : 'This invite link is invalid, expired, or has already been used.'}
                        </p>
                        <button
                            onClick={() => onDone()}
                            className="px-4 py-2 rounded-xl border border-white/15 text-xs text-white/70 hover:bg-white/5"
                        >
                            {isEs ? 'Volver al inicio' : 'Back to login'}
                        </button>
                    </div>
                ) : (
                    <form onSubmit={handleSubmit} className="space-y-4">
                        <p className="text-xs text-white/60 text-center">
                            {isEs
                                ? 'Elegí tu usuario y contraseña. Esta clave cifra tu base de datos privada.'
                                : 'Choose your username and password. This passphrase encrypts your private enclave.'}
                            {status.daily_global_quota
                                ? isEs
                                    ? ` Cuota diaria inicial: ${status.daily_global_quota} consultas.`
                                    : ` Initial daily shared quota: ${status.daily_global_quota} requests.`
                                : ''}
                        </p>

                        <label className="block space-y-1">
                            <span className="text-[11px] font-mono uppercase text-white/50">
                                {isEs ? 'Usuario' : 'Username'}
                            </span>
                            <div className="relative">
                                <User className="w-4 h-4 text-white/30 absolute left-3 top-3" />
                                <input
                                    type="text"
                                    value={username}
                                    onChange={(e) => setUsername(e.target.value)}
                                    autoComplete="username"
                                    className="w-full pl-9 pr-3 py-2.5 rounded-xl bg-white/5 border border-white/15 text-sm focus:outline-none focus:border-aegis-cyan/60"
                                    placeholder={isEs ? 'tu_usuario' : 'your_username'}
                                />
                            </div>
                        </label>

                        <label className="block space-y-1">
                            <span className="text-[11px] font-mono uppercase text-white/50">
                                {isEs ? 'Contraseña' : 'Password'}
                            </span>
                            <div className="relative">
                                <Lock className="w-4 h-4 text-white/30 absolute left-3 top-3" />
                                <input
                                    type="password"
                                    value={passphrase}
                                    onChange={(e) => setPassphrase(e.target.value)}
                                    autoComplete="new-password"
                                    className="w-full pl-9 pr-3 py-2.5 rounded-xl bg-white/5 border border-white/15 text-sm focus:outline-none focus:border-aegis-cyan/60"
                                    placeholder="••••••••"
                                />
                            </div>
                        </label>

                        {error && (
                            <div className="text-xs text-red-400 bg-red-500/10 border border-red-500/30 rounded-lg px-3 py-2">
                                {error}
                            </div>
                        )}

                        <button
                            type="submit"
                            disabled={submitting}
                            className="w-full py-2.5 rounded-xl bg-aegis-cyan/20 border border-aegis-cyan/40 text-aegis-cyan font-semibold text-sm hover:bg-aegis-cyan/30 transition-colors disabled:opacity-50"
                        >
                            {submitting
                                ? isEs
                                    ? 'Creando cuenta...'
                                    : 'Creating account...'
                                : isEs
                                  ? 'Crear mi cuenta'
                                  : 'Create account'}
                        </button>
                    </form>
                )}
            </div>
        </div>
    );
};
