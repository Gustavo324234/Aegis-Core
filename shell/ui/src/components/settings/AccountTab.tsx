import React, { useState, useEffect, useCallback } from 'react';
import { Globe, RefreshCw, Trash2, QrCode, LogOut, Cloud, Users, UserPlus, Key } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import UserPasswordChange from '../UserPasswordChange';
import ConnectedAccountsTab from '../ConnectedAccountsTab';

export const AccountTab: React.FC<{ tenantId: string; sessionKey: string; onClose: () => void; onOpenOrion?: () => void; onOpenQR?: () => void }> = ({ tenantId, sessionKey, onClose, onOpenOrion, onOpenQR }) => {
    const { t, lang, setLanguage } = useTranslation();
    const { logout, isOwner, setIsOwner } = useAegisStore(
        useShallow((s) => ({
            logout: s.logout,
            isOwner: s.isOwner,
            setIsOwner: s.setIsOwner,
        })),
    );
    const [teamUsers, setTeamUsers] = useState<{ tenant_id: string; username: string; role: string }[]>([]);
    const [loadingUsers, setLoadingUsers] = useState(false);
    const [newSubUser, setNewSubUser] = useState('');
    const [newSubPass, setNewSubPass] = useState('');
    const [creatingUser, setCreatingUser] = useState(false);
    const [createdCreds, setCreatedCreds] = useState<{ username: string; tempPass?: string } | null>(null);
    const [teamMsg, setTeamMsg] = useState<string | null>(null);
    const [resetTarget, setResetTarget] = useState<string | null>(null);
    const [resetNewPass, setResetNewPass] = useState('');

    const loadTeamUsers = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoadingUsers(true);
        try {
            const res = await fetch('/api/admin/tenants', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (res.ok) {
                const data = (await res.json()) as { tenants?: { tenant_id: string; username: string; role: string }[] };
                setTeamUsers(data.tenants || []);
                if (!isOwner) setIsOwner(true);
            }
        } catch {
            // Silent when not owner/master
        } finally {
            setLoadingUsers(false);
        }
    }, [tenantId, sessionKey, isOwner, setIsOwner]);

    useEffect(() => {
        void loadTeamUsers();
    }, [loadTeamUsers]);

    const handleCreateSubuser = async (e: React.FormEvent) => {
        e.preventDefault();
        const uname = newSubUser.trim().toLowerCase();
        if (!uname) return;
        setCreatingUser(true);
        setTeamMsg(null);
        setCreatedCreds(null);
        try {
            const res = await fetch('/api/admin/tenant', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    username: uname,
                    ...(newSubPass.trim().length >= 6 ? { password: newSubPass.trim() } : {}),
                }),
            });
            const data = (await res.json().catch(() => ({}))) as {
                tenant_id?: string;
                temporary_passphrase?: string;
                error?: string;
            };
            if (res.ok) {
                setNewSubUser('');
                setNewSubPass('');
                setCreatedCreds({
                    username: data.tenant_id || uname,
                    tempPass: data.temporary_passphrase || undefined,
                });
                await loadTeamUsers();
            } else {
                setTeamMsg(data.error || 'Error');
            }
        } finally {
            setCreatingUser(false);
        }
    };

    const handleDeleteSubuser = async (target: string) => {
        if (!window.confirm(`${t('delete')} ${target}?`)) return;
        const res = await fetch(`/api/admin/tenant/${encodeURIComponent(target)}`, {
            method: 'DELETE',
            headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
        });
        if (res.ok) await loadTeamUsers();
    };

    const handleResetSubuserPassword = async (target: string) => {
        if (resetNewPass.trim().length < 6) return;
        const res = await fetch('/api/admin/reset_password', {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
            body: JSON.stringify({ tenant_id: target, new_passphrase: resetNewPass.trim() }),
        });
        if (res.ok) {
            setResetTarget(null);
            setResetNewPass('');
            setTeamMsg(`${t('password_changed_success')} (${target})`);
        }
    };

    return (
        <div className="space-y-6">
            {/* Accesos rápidos: antes había que buscar estas funciones en otras pestañas */}
            <div className="space-y-3 pt-1">
                <div>
                    <p className="text-[11px] font-mono font-bold uppercase tracking-widest text-aegis-cyan">
                        Conectar Aegis
                    </p>
                    <p className="text-[10px] font-mono text-white/40 mt-1">
                        Accesos directos a Orion ID, Google y la app móvil.
                    </p>
                </div>
                <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                    <button
                        type="button"
                        onClick={() => {
                            window.open('https://orioncrea.com/', '_blank', 'noopener,noreferrer');
                            onOpenOrion?.();
                        }}
                        className="p-4 text-left rounded-xl bg-aegis-cyan/5 hover:bg-aegis-cyan/10 border border-aegis-cyan/25 transition-colors space-y-2"
                    >
                        <Cloud className="w-5 h-5 text-aegis-cyan" />
                        <p className="text-[11px] font-mono font-bold uppercase tracking-wider text-white/80">Aegis Connect</p>
                        <p className="text-[9px] font-mono text-white/40 leading-snug">Ingresá con Google en Orion ID, generá el token de Aegis y pegalo en Motor IA.</p>
                    </button>
                    <button
                        type="button"
                        onClick={() => document.getElementById('connected-accounts')?.scrollIntoView({ behavior: 'smooth', block: 'start' })}
                        className="p-4 text-left rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 transition-colors space-y-2"
                    >
                        <Globe className="w-5 h-5 text-blue-400" />
                        <p className="text-[11px] font-mono font-bold uppercase tracking-wider text-white/80">Google Calendar</p>
                        <p className="text-[9px] font-mono text-white/40 leading-snug">Configurá el OAuth Client y vinculá tu cuenta (abajo en esta pestaña).</p>
                    </button>
                    <button
                        type="button"
                        onClick={() => onOpenQR?.()}
                        className="p-4 text-left rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 transition-colors space-y-2"
                    >
                        <QrCode className="w-5 h-5 text-emerald-400" />
                        <p className="text-[11px] font-mono font-bold uppercase tracking-wider text-white/80">App Android</p>
                        <p className="text-[9px] font-mono text-white/40 leading-snug">Ver QR para vincular el teléfono y descargar el APK.</p>
                    </button>
                </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                <div className="flex items-center gap-3 p-4 bg-white/5 border border-white/10 rounded-xl">
                    <Globe className="w-5 h-5 text-aegis-cyan shrink-0" />
                    <div className="flex-1 min-w-0">
                        <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest mb-1.5">
                            {t('language')}
                        </p>
                        <select
                            value={lang}
                            onChange={(e) => setLanguage(e.target.value as 'es' | 'en')}
                            className="w-full bg-black/40 border border-white/10 rounded-lg py-2 px-3 text-sm font-mono focus:border-aegis-cyan/50 focus:ring-0 transition-all cursor-pointer"
                        >
                            <option value="es">Español</option>
                            <option value="en">English</option>
                        </select>
                    </div>
                </div>

                <div className="flex items-center justify-between gap-3 p-4 bg-white/5 border border-white/10 rounded-xl">
                    <div className="min-w-0">
                        <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest mb-1">
                            {t('mobile_app_android')}
                        </p>
                        <p className="text-xs text-white/75 truncate">
                            {t('link_phone_qr')}
                        </p>
                    </div>
                    <button
                        type="button"
                        onClick={() => onOpenQR?.()}
                        className="px-3 py-2 rounded-xl bg-aegis-cyan/15 hover:bg-aegis-cyan/25 border border-aegis-cyan/35 text-xs font-mono font-bold text-aegis-cyan flex items-center gap-1.5 shrink-0 transition-colors"
                    >
                        <QrCode className="w-4 h-4" />
                        QR
                    </button>
                </div>
            </div>

            {(isOwner || teamUsers.length > 0) && (
                <div className="pt-4 border-t border-white/10 space-y-3">
                    <div className="flex items-center justify-between gap-2">
                        <div>
                            <p className="text-[11px] font-mono text-aegis-cyan uppercase tracking-wider flex items-center gap-1.5">
                                <Users className="w-3.5 h-3.5" />
                                {t('team_users_title')}
                            </p>
                            <p className="text-[11px] text-white/45 mt-0.5">{t('team_users_desc')}</p>
                        </div>
                        <button
                            type="button"
                            onClick={() => { void loadTeamUsers(); }}
                            className="p-1.5 rounded-lg bg-white/5 hover:bg-white/10 text-white/50 hover:text-white"
                            title={t('sync_now')}
                        >
                            <RefreshCw className={`w-3.5 h-3.5 ${loadingUsers ? 'animate-spin text-aegis-cyan' : ''}`} />
                        </button>
                    </div>

                    <form onSubmit={(e) => { void handleCreateSubuser(e); }} className="flex flex-col sm:flex-row gap-2">
                        <input
                            type="text"
                            value={newSubUser}
                            onChange={(e) => setNewSubUser(e.target.value)}
                            placeholder={t('subuser_username')}
                            className="flex-1 bg-black/40 border border-white/10 rounded-xl px-3 py-2 text-xs text-white focus:border-aegis-cyan/50 focus:outline-none"
                        />
                        <input
                            type="password"
                            value={newSubPass}
                            onChange={(e) => setNewSubPass(e.target.value)}
                            placeholder={t('subuser_password_optional')}
                            className="flex-1 bg-black/40 border border-white/10 rounded-xl px-3 py-2 text-xs text-white focus:border-aegis-cyan/50 focus:outline-none"
                        />
                        <button
                            type="submit"
                            disabled={creatingUser || !newSubUser.trim()}
                            className="px-3.5 py-2 rounded-xl bg-aegis-cyan/20 hover:bg-aegis-cyan/30 border border-aegis-cyan/35 text-xs font-mono font-bold text-aegis-cyan flex items-center justify-center gap-1.5 disabled:opacity-40 shrink-0"
                        >
                            <UserPlus className="w-3.5 h-3.5" />
                            {t('create_subuser')}
                        </button>
                    </form>

                    {createdCreds && (
                        <div className="p-3 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs font-mono text-emerald-300">
                            {t('enclave_operational')}: <strong>{createdCreds.username}</strong>
                            {createdCreds.tempPass ? ` · ${t('temp_password')}: ${createdCreds.tempPass}` : ''}
                        </div>
                    )}
                    {teamMsg && (
                        <div className="p-2.5 rounded-xl bg-aegis-cyan/10 border border-aegis-cyan/25 text-xs font-mono text-aegis-cyan">
                            {teamMsg}
                        </div>
                    )}

                    <div className="space-y-1.5">
                        {teamUsers.map((u) => {
                            const isOwnerUser = u.role === 'owner' || u.tenant_id === tenantId;
                            return (
                                <div key={u.tenant_id} className="p-2.5 rounded-xl bg-white/[0.03] border border-white/5 flex flex-wrap items-center justify-between gap-2 text-xs">
                                    <div className="flex items-center gap-2">
                                        <span className="font-mono font-semibold text-white/90">{u.tenant_id}</span>
                                        <span className={`px-2 py-0.5 rounded-full text-[10px] font-mono ${isOwnerUser ? 'bg-aegis-cyan/15 text-aegis-cyan border border-aegis-cyan/30' : 'bg-white/10 text-white/60'}`}>
                                            {isOwnerUser ? t('role_owner_badge') : t('role_user_badge')}
                                        </span>
                                    </div>
                                    {!isOwnerUser && (
                                        <div className="flex items-center gap-1.5">
                                            {resetTarget === u.tenant_id ? (
                                                <>
                                                    <input
                                                        type="password"
                                                        value={resetNewPass}
                                                        onChange={(e) => setResetNewPass(e.target.value)}
                                                        placeholder={t('new_password')}
                                                        className="w-28 bg-black/50 border border-white/15 rounded-lg px-2 py-1 text-[11px] text-white"
                                                    />
                                                    <button
                                                        type="button"
                                                        onClick={() => { void handleResetSubuserPassword(u.tenant_id); }}
                                                        className="px-2 py-1 rounded-lg bg-aegis-cyan/20 text-aegis-cyan text-[10px] font-mono"
                                                    >
                                                        OK
                                                    </button>
                                                    <button
                                                        type="button"
                                                        onClick={() => { setResetTarget(null); setResetNewPass(''); }}
                                                        className="px-2 py-1 rounded-lg bg-white/5 text-white/50 text-[10px] font-mono"
                                                    >
                                                        ×
                                                    </button>
                                                </>
                                            ) : (
                                                <button
                                                    type="button"
                                                    onClick={() => setResetTarget(u.tenant_id)}
                                                    className="p-1.5 rounded-lg text-white/45 hover:text-aegis-cyan hover:bg-aegis-cyan/10"
                                                    title={t('reset_subuser_pass')}
                                                >
                                                    <Key className="w-3.5 h-3.5" />
                                                </button>
                                            )}
                                            <button
                                                type="button"
                                                onClick={() => { void handleDeleteSubuser(u.tenant_id); }}
                                                className="p-1.5 rounded-lg text-white/45 hover:text-red-400 hover:bg-red-500/10"
                                                title={t('delete')}
                                            >
                                                <Trash2 className="w-3.5 h-3.5" />
                                            </button>
                                        </div>
                                    )}
                                </div>
                            );
                        })}
                    </div>
                </div>
            )}

            <div id="connected-accounts" className="pt-4 border-t border-white/10">
                <ConnectedAccountsTab tenantId={tenantId} sessionKey={sessionKey} />
            </div>

            <div className="pt-4 border-t border-white/10">
                <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest mb-4">
                    {t('change_password')}
                </p>
                <UserPasswordChange />
            </div>

            <div className="pt-4 border-t border-white/10 flex items-center justify-between gap-3">
                <span className="text-[11px] font-mono text-white/40">
                    {t('active_session_label')} <strong className="text-white/80">{tenantId}</strong>
                </span>
                <button
                    type="button"
                    onClick={() => {
                        onClose();
                        logout();
                    }}
                    className="px-4 py-2 rounded-xl bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 text-xs font-mono font-bold text-red-400 flex items-center gap-2 transition-colors"
                >
                    <LogOut className="w-3.5 h-3.5" />
                    {t('disconnect')}
                </button>
            </div>

        </div>
    );
};

