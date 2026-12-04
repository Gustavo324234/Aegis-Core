pub mod cdp;
pub mod guards;
pub mod snapshot;

use crate::enclave::TenantDB;
use anyhow::{anyhow, Result};
use cdp::CdpClient;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use snapshot::{format_compact_snapshot, parse_snapshot_json, PageSnapshot, SNAPSHOT_EXTRACT_JS};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{broadcast, Mutex};
use tracing::{info, warn};

const HIBERNATION_IDLE_SECS: u64 = 15 * 60;
const MAX_NETWORK_LOG: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    Agent,
    User,
    WaitingUserTakeover,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserTabSummary {
    pub tab_id: String,
    pub target_id: String,
    pub session_id: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkLogEntry {
    pub method: String,
    pub url: String,
    pub status: Option<i64>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data")]
pub enum BrowserStreamEvent {
    #[serde(rename = "browser_state")]
    State {
        tenant_id: String,
        tabs: Vec<BrowserTabSummary>,
        active_tab_id: Option<String>,
        url: String,
        title: String,
        control_mode: ControlMode,
        agent_step: String,
    },
    #[serde(rename = "screencast_frame")]
    ScreencastFrame {
        tenant_id: String,
        tab_id: String,
        data_base64: String,
    },
    #[serde(rename = "network_log")]
    NetworkLog {
        tenant_id: String,
        entries: Vec<NetworkLogEntry>,
    },
}

struct TenantBrowserSession {
    child: Child,
    cdp: Arc<CdpClient>,
    tabs: Vec<BrowserTabSummary>,
    active_tab_id: Option<String>,
    control_mode: ControlMode,
    agent_step: String,
    last_refs: Vec<snapshot::InteractiveRef>,
    network_log: VecDeque<NetworkLogEntry>,
    last_activity: Instant,
    screencast_started: bool,
}

/// Discovers an installed Chromium-based browser binary.
pub fn discover_browser_binary() -> Option<PathBuf> {
    if let Ok(env_bin) = std::env::var("AEGIS_BROWSER_BIN") {
        let p = PathBuf::from(env_bin.trim());
        if p.exists() {
            return Some(p);
        }
    }

    let candidates: &[&str] = if cfg!(windows) {
        &[
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ]
    } else {
        &[
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/usr/bin/google-chrome",
            "/usr/bin/microsoft-edge",
            "/snap/bin/chromium",
        ]
    };

    for raw in candidates {
        let p = PathBuf::from(raw);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn tenant_browser_profile_dir(data_dir: &Path, tenant_id: &str) -> PathBuf {
    data_dir
        .join("users")
        .join(tenant_id)
        .join("browser_profile")
}

pub struct BrowserManager {
    data_dir: PathBuf,
    sessions: Arc<Mutex<HashMap<String, TenantBrowserSession>>>,
    events_tx: broadcast::Sender<BrowserStreamEvent>,
}

impl BrowserManager {
    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(256);
        let mgr = Arc::new(Self {
            data_dir,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            events_tx,
        });
        mgr.spawn_hibernation_reaper();
        mgr
    }

    pub fn subscribe(&self) -> broadcast::Receiver<BrowserStreamEvent> {
        self.events_tx.subscribe()
    }

    fn spawn_hibernation_reaper(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            loop {
                interval.tick().await;
                let Some(mgr) = weak.upgrade() else {
                    break;
                };
                let mut guard = mgr.sessions.lock().await;
                let stale_tenants: Vec<String> = guard
                    .iter()
                    .filter(|(_, s)| {
                        s.control_mode != ControlMode::User
                            && s.last_activity.elapsed().as_secs() >= HIBERNATION_IDLE_SECS
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for tid in stale_tenants {
                    if let Some(mut session) = guard.remove(&tid) {
                        info!(tenant = %tid, "Auto-hibernating idle Chromium session (profile preserved)");
                        let _ = session.child.kill().await;
                    }
                }
            }
        });
    }

    /// Ensures a tenant-isolated Chromium CDP instance is running.
    async fn ensure_session(&self, tenant_id: &str) -> Result<()> {
        {
            let mut guard = self.sessions.lock().await;
            if let Some(sess) = guard.get_mut(tenant_id) {
                if matches!(sess.child.try_wait(), Ok(None)) {
                    sess.last_activity = Instant::now();
                    return Ok(());
                }
                guard.remove(tenant_id);
            }
        }

        let bin = discover_browser_binary().ok_or_else(|| {
            anyhow!("No se encontró Chrome/Edge/Chromium instalado (configurá AEGIS_BROWSER_BIN).")
        })?;
        let profile_dir = tenant_browser_profile_dir(&self.data_dir, tenant_id);
        tokio::fs::create_dir_all(&profile_dir).await?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&profile_dir, std::fs::Permissions::from_mode(0o700));
        }

        let mut cmd = Command::new(&bin);
        cmd.arg(format!("--user-data-dir={}", profile_dir.display()))
            .arg("--headless=new")
            .arg("--remote-debugging-port=0")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-sync")
            .arg("--window-size=1280,800")
            .arg("about:blank")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);

        let mut child = cmd
            .spawn()
            .map_err(|e| anyhow!("No se pudo lanzar Chromium ({}): {}", bin.display(), e))?;

        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow!("No se pudo capturar stderr de Chromium"))?;
        let mut reader = BufReader::new(stderr).lines();
        let ws_url = tokio::time::timeout(Duration::from_secs(12), async {
            while let Ok(Some(line)) = reader.next_line().await {
                if let Some(idx) = line.find("ws://") {
                    return Ok(line[idx..].trim().to_string());
                }
            }
            Err(anyhow!("Chromium finalizó sin exponer endpoint CDP"))
        })
        .await
        .map_err(|_| anyhow!("Timeout esperando endpoint CDP de Chromium"))??;

        let cdp = CdpClient::connect(&ws_url).await?;
        let (target_id, session_id) = cdp.create_and_attach_tab("about:blank").await?;
        let tab_id = "tab-1".to_string();

        // Forward screencast frames and network summaries to UI subscribers.
        let mut cdp_events = cdp.subscribe_events();
        let events_tx = self.events_tx.clone();
        let sessions_ref = Arc::clone(&self.sessions);
        let tid_bg = tenant_id.to_string();
        tokio::spawn(async move {
            while let Ok(ev) = cdp_events.recv().await {
                match ev.method.as_str() {
                    "Page.screencastFrame" => {
                        let ev_sid = ev.session_id.clone();
                        let frame_data = ev
                            .params
                            .get("data")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let ack_id = ev.params.get("sessionId").and_then(|v| v.as_i64());

                        let resolved = {
                            let guard = sessions_ref.lock().await;
                            guard.get(&tid_bg).and_then(|sess| {
                                let matched = ev_sid
                                    .as_deref()
                                    .and_then(|s| sess.tabs.iter().find(|t| t.session_id == s))
                                    .or_else(|| {
                                        sess.active_tab_id.as_ref().and_then(|id| {
                                            sess.tabs.iter().find(|t| &t.tab_id == id)
                                        })
                                    })
                                    .or_else(|| sess.tabs.first());
                                matched.map(|tab| {
                                    let is_active =
                                        sess.active_tab_id.as_deref() == Some(tab.tab_id.as_str());
                                    (
                                        tab.tab_id.clone(),
                                        tab.session_id.clone(),
                                        is_active,
                                        Arc::clone(&sess.cdp),
                                    )
                                })
                            })
                        };

                        if let Some((tab_id_ev, cdp_sid, is_active, cdp_ack)) = resolved {
                            if is_active {
                                if let Some(data_b64) = frame_data {
                                    let _ = events_tx.send(BrowserStreamEvent::ScreencastFrame {
                                        tenant_id: tid_bg.clone(),
                                        tab_id: tab_id_ev,
                                        data_base64: data_b64,
                                    });
                                }
                            }
                            if let Some(ack) = ack_id {
                                let ack_params = json!({ "sessionId": ack });
                                let _ = cdp_ack
                                    .call(Some(&cdp_sid), "Page.screencastFrameAck", ack_params)
                                    .await;
                            }
                        }
                    }
                    "Network.responseReceived" => {
                        let url = ev
                            .params
                            .get("response")
                            .and_then(|r| r.get("url"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let status = ev
                            .params
                            .get("response")
                            .and_then(|r| r.get("status"))
                            .and_then(|v| v.as_i64());
                        if !url.is_empty() && !url.starts_with("data:") {
                            let mut guard = sessions_ref.lock().await;
                            if let Some(sess) = guard.get_mut(&tid_bg) {
                                sess.network_log.push_back(NetworkLogEntry {
                                    method: "GET".to_string(),
                                    url,
                                    status,
                                    duration_ms: None,
                                });
                                while sess.network_log.len() > MAX_NETWORK_LOG {
                                    sess.network_log.pop_front();
                                }
                                let entries: Vec<_> = sess.network_log.iter().cloned().collect();
                                let _ = events_tx.send(BrowserStreamEvent::NetworkLog {
                                    tenant_id: tid_bg.clone(),
                                    entries,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        });

        let tab = BrowserTabSummary {
            tab_id: tab_id.clone(),
            target_id,
            session_id,
            url: "about:blank".to_string(),
            title: "Nueva pestaña".to_string(),
        };

        let mut guard = self.sessions.lock().await;
        guard.insert(
            tenant_id.to_string(),
            TenantBrowserSession {
                child,
                cdp,
                tabs: vec![tab],
                active_tab_id: Some(tab_id),
                control_mode: ControlMode::Agent,
                agent_step: "Listo".to_string(),
                last_refs: Vec::new(),
                network_log: VecDeque::new(),
                last_activity: Instant::now(),
                screencast_started: false,
            },
        );
        drop(guard);
        self.broadcast_state(tenant_id).await;
        Ok(())
    }

    pub async fn broadcast_state(&self, tenant_id: &str) {
        let guard = self.sessions.lock().await;
        let Some(sess) = guard.get(tenant_id) else {
            return;
        };
        let active_tab = sess
            .active_tab_id
            .as_ref()
            .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id));
        let _ = self.events_tx.send(BrowserStreamEvent::State {
            tenant_id: tenant_id.to_string(),
            tabs: sess.tabs.clone(),
            active_tab_id: sess.active_tab_id.clone(),
            url: active_tab.map(|t| t.url.clone()).unwrap_or_default(),
            title: active_tab.map(|t| t.title.clone()).unwrap_or_default(),
            control_mode: sess.control_mode,
            agent_step: sess.agent_step.clone(),
        });
    }

    pub async fn start_screencast_if_needed(&self, tenant_id: &str) {
        let (cdp, sid) = {
            let mut guard = self.sessions.lock().await;
            let Some(sess) = guard.get_mut(tenant_id) else {
                return;
            };
            if sess.screencast_started {
                return;
            }
            let Some(sid) = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
            else {
                return;
            };
            sess.screencast_started = true;
            (Arc::clone(&sess.cdp), sid)
        };
        let _ = cdp
            .call(
                Some(&sid),
                "Page.startScreencast",
                json!({ "format": "jpeg", "quality": 65, "maxWidth": 1280, "maxHeight": 800 }),
            )
            .await;
    }

    pub async fn open_and_inspect(
        &self,
        tenant_id: &str,
        url: &str,
        wait_ms: Option<u64>,
        as_user: bool,
    ) -> Result<String> {
        let target_url = if as_user {
            guards::validate_user_navigation_url(url).map_err(|e| anyhow!(e))?
        } else {
            guards::validate_agent_navigation_url(url, &[]).map_err(|e| anyhow!(e))?
        };
        self.ensure_session(tenant_id).await?;

        let (cdp, sid) = {
            let mut guard = self.sessions.lock().await;
            let sess = guard
                .get_mut(tenant_id)
                .ok_or_else(|| anyhow!("Sesión de navegador no encontrada"))?;
            if !as_user && sess.control_mode == ControlMode::User {
                return Err(anyhow!(
                    "El usuario tiene el control manual del navegador. Esperá a que devuelva el control a Aegis."
                ));
            }
            sess.agent_step = format!("Navegando a {}", target_url);
            sess.last_activity = Instant::now();
            let sid = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
                .ok_or_else(|| anyhow!("No hay pestaña activa"))?;
            (Arc::clone(&sess.cdp), sid)
        };
        self.broadcast_state(tenant_id).await;

        cdp.call(Some(&sid), "Page.navigate", json!({ "url": target_url }))
            .await?;
        let delay = wait_ms.unwrap_or(1200).clamp(250, 8000);
        tokio::time::sleep(Duration::from_millis(delay)).await;

        self.capture_compact_snapshot(tenant_id).await
    }

    pub async fn capture_compact_snapshot(&self, tenant_id: &str) -> Result<String> {
        let (cdp, sid) = {
            let guard = self.sessions.lock().await;
            let sess = guard
                .get(tenant_id)
                .ok_or_else(|| anyhow!("No hay sesión de navegador abierta"))?;
            let sid = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
                .ok_or_else(|| anyhow!("No hay pestaña activa"))?;
            (Arc::clone(&sess.cdp), sid)
        };

        let eval = cdp
            .call(
                Some(&sid),
                "Runtime.evaluate",
                json!({ "expression": SNAPSHOT_EXTRACT_JS, "returnByValue": true }),
            )
            .await?;
        let raw_json = eval
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("No se pudo extraer snapshot del DOM"))?;

        let mut snap: PageSnapshot =
            parse_snapshot_json(raw_json, "Ready").ok_or_else(|| anyhow!("Snapshot inválido"))?;

        let challenge = guards::detect_user_challenge(&snap.url, &snap.visible_text);
        if challenge != guards::ChallengeDetection::None {
            snap.status = "WaitingUserTakeover".to_string();
        }

        {
            let mut guard = self.sessions.lock().await;
            if let Some(sess) = guard.get_mut(tenant_id) {
                sess.last_refs = snap.refs.clone();
                sess.last_activity = Instant::now();
                if let Some(active_id) = sess.active_tab_id.clone() {
                    if let Some(tab) = sess.tabs.iter_mut().find(|t| t.tab_id == active_id) {
                        tab.url = snap.url.clone();
                        tab.title = snap.title.clone();
                    }
                }
                if challenge != guards::ChallengeDetection::None {
                    sess.control_mode = ControlMode::WaitingUserTakeover;
                    sess.agent_step = match &challenge {
                        guards::ChallengeDetection::Captcha { provider } => {
                            format!(
                                "Pausado por {} — requiere intervención del usuario",
                                provider
                            )
                        }
                        guards::ChallengeDetection::TwoFactorAuth => {
                            "Pausado por 2FA/OTP — requiere intervención del usuario".to_string()
                        }
                        guards::ChallengeDetection::LoginRequired => {
                            "Inicio de sesión requerido — tomá el control o usá bóveda".to_string()
                        }
                        guards::ChallengeDetection::None => sess.agent_step.clone(),
                    };
                } else if sess.control_mode == ControlMode::Agent {
                    sess.agent_step = "Página inspeccionada".to_string();
                }
            }
        }
        self.broadcast_state(tenant_id).await;
        Ok(format_compact_snapshot(&snap))
    }

    pub async fn interact(
        &self,
        tenant_id: &str,
        session_key: &str,
        action: &str,
        ref_id: Option<usize>,
        text: Option<&str>,
        key: Option<&str>,
    ) -> Result<String> {
        let (cdp, sid, target_ref, current_url) = {
            let mut guard = self.sessions.lock().await;
            let sess = guard
                .get_mut(tenant_id)
                .ok_or_else(|| anyhow!("No hay sesión de navegador abierta"))?;
            if sess.control_mode != ControlMode::Agent {
                return Err(anyhow!(
                    "El navegador está bajo control del usuario ({:?}). Esperá a que devuelva el control a Aegis.",
                    sess.control_mode
                ));
            }
            sess.last_activity = Instant::now();
            let sid = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
                .ok_or_else(|| anyhow!("No hay pestaña activa"))?;
            let current_url = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.url.clone())
                .unwrap_or_default();
            let target_ref =
                ref_id.and_then(|rid| sess.last_refs.iter().find(|r| r.ref_id == rid).cloned());
            (Arc::clone(&sess.cdp), sid, target_ref, current_url)
        };

        if matches!(action, "click" | "press") {
            let domain = guards::parse_http_url(&current_url)
                .map(|(_, h, _)| h)
                .unwrap_or_default();
            let trust_level = if !domain.is_empty() && !session_key.is_empty() {
                TenantDB::open(tenant_id, session_key)
                    .ok()
                    .and_then(|db| db.get_browser_domain_policy(&domain).ok().flatten())
            } else {
                None
            };
            let desc = target_ref
                .as_ref()
                .map(|r| format!("{} {}", r.role, r.label))
                .unwrap_or_else(|| key.unwrap_or("").to_string());
            let is_submit =
                target_ref.as_ref().map(|r| r.is_submit).unwrap_or(false) || key == Some("Enter");

            if let guards::HardGateDecision::RequireConfirmation { reason } =
                guards::check_hard_gate(&desc, trust_level.as_deref(), is_submit)
            {
                if !session_key.is_empty() {
                    if let Ok(db) = TenantDB::open(tenant_id, session_key) {
                        let sel = target_ref.as_ref().map(|r| r.selector.clone());
                        let payload = json!({
                            "url": current_url,
                            "action": action,
                            "ref_id": ref_id,
                            "selector": sel,
                            "key": key,
                        });
                        let _ = db.create_proactive_proposal(
                            "web_action",
                            &format!("Confirmar acción web: {}", desc.trim()),
                            &reason,
                            &payload.to_string(),
                            1.0,
                            "browser_hard_gate",
                        );
                    }
                }
                return Err(anyhow!("HARD_GATE: {}", reason));
            }
        }

        match action {
            "click" => {
                let r = target_ref.ok_or_else(|| anyhow!("ref_id inválido o no encontrado"))?;
                let js = format!(
                    "(() => {{ const el = document.querySelector('{}'); if (!el) return false; el.click(); return true; }})()",
                    r.selector.replace('\'', "\\'")
                );
                cdp.call(Some(&sid), "Runtime.evaluate", json!({ "expression": js }))
                    .await?;
            }
            "type" => {
                let r = target_ref.ok_or_else(|| anyhow!("ref_id inválido o no encontrado"))?;
                let val = text.unwrap_or("");
                let js = format!(
                    "(() => {{ const el = document.querySelector('{}'); if (!el) return false; el.focus(); el.value = {}; el.dispatchEvent(new Event('input', {{ bubbles: true }})); return true; }})()",
                    r.selector.replace('\'', "\\'"),
                    serde_json::to_string(val)?
                );
                cdp.call(Some(&sid), "Runtime.evaluate", json!({ "expression": js }))
                    .await?;
            }
            "press" => {
                let k = key.unwrap_or("Enter");
                cdp.call(
                    Some(&sid),
                    "Input.dispatchKeyEvent",
                    json!({ "type": "keyDown", "key": k }),
                )
                .await?;
                cdp.call(
                    Some(&sid),
                    "Input.dispatchKeyEvent",
                    json!({ "type": "keyUp", "key": k }),
                )
                .await?;
            }
            "scroll" => {
                cdp.call(
                    Some(&sid),
                    "Runtime.evaluate",
                    json!({ "expression": "window.scrollBy(0, 500)" }),
                )
                .await?;
            }
            "back" => {
                cdp.call(
                    Some(&sid),
                    "Runtime.evaluate",
                    json!({ "expression": "history.back()" }),
                )
                .await?;
            }
            other => return Err(anyhow!("Acción de navegador no soportada: {}", other)),
        }

        tokio::time::sleep(Duration::from_millis(600)).await;
        self.capture_compact_snapshot(tenant_id).await
    }

    /// Executes a web action (`click` or `press`) that the user explicitly approved via a
    /// Hard Gate `web_action` Action Card, bypassing the duplicate Hard Gate prompt.
    pub async fn execute_confirmed_action(
        &self,
        tenant_id: &str,
        action: &str,
        ref_id: Option<usize>,
        selector: Option<&str>,
        key: Option<&str>,
    ) -> Result<String> {
        let (cdp, sid, resolved_selector) = {
            let mut guard = self.sessions.lock().await;
            let sess = guard
                .get_mut(tenant_id)
                .ok_or_else(|| anyhow!("No hay sesión de navegador abierta"))?;
            sess.last_activity = Instant::now();
            let sid = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
                .ok_or_else(|| anyhow!("No hay pestaña activa"))?;
            let sel = selector
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    ref_id.and_then(|rid| {
                        sess.last_refs
                            .iter()
                            .find(|r| r.ref_id == rid)
                            .map(|r| r.selector.clone())
                    })
                });
            (Arc::clone(&sess.cdp), sid, sel)
        };

        match action {
            "click" => {
                let sel = resolved_selector
                    .ok_or_else(|| anyhow!("No se encontró el selector de la acción web"))?;
                let escaped = sel.replace('\'', "\\'");
                let js = format!(
                    "(() => {{ const el = document.querySelector('{}'); if (!el) return false; el.click(); return true; }})()",
                    escaped
                );
                cdp.call(Some(&sid), "Runtime.evaluate", json!({ "expression": js }))
                    .await?;
            }
            "press" => {
                let k = key.unwrap_or("Enter");
                cdp.call(
                    Some(&sid),
                    "Input.dispatchKeyEvent",
                    json!({ "type": "keyDown", "key": k }),
                )
                .await?;
                cdp.call(
                    Some(&sid),
                    "Input.dispatchKeyEvent",
                    json!({ "type": "keyUp", "key": k }),
                )
                .await?;
            }
            other => return Err(anyhow!("Acción web confirmada no soportada: {}", other)),
        }

        tokio::time::sleep(Duration::from_millis(600)).await;
        self.capture_compact_snapshot(tenant_id).await
    }

    /// Blind credential injection: validates HTTPS origin match, injects via CDP,
    /// clears buffers, and returns only `{ "status": "filled", "domain": domain }`.
    pub async fn fill_saved_credential(
        &self,
        tenant_id: &str,
        session_key: &str,
        domain: &str,
    ) -> Result<Value> {
        let current_url = {
            let guard = self.sessions.lock().await;
            let sess = guard
                .get(tenant_id)
                .ok_or_else(|| anyhow!("No hay sesión de navegador abierta"))?;
            sess.active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.url.clone())
                .unwrap_or_default()
        };

        guards::verify_credential_origin(&current_url, domain).map_err(|e| anyhow!(e))?;

        let db = TenantDB::open(tenant_id, session_key)?;
        let Some((mut username, mut secret)) = db.get_site_credential_secret(domain)? else {
            return Err(anyhow!(
                "No hay credenciales guardadas en la bóveda para '{}'",
                domain
            ));
        };

        let (cdp, sid) = {
            let guard = self.sessions.lock().await;
            let sess = guard
                .get(tenant_id)
                .ok_or_else(|| anyhow!("No hay sesión de navegador abierta"))?;
            let sid = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
                .ok_or_else(|| anyhow!("No hay pestaña activa"))?;
            (Arc::clone(&sess.cdp), sid)
        };

        let focus_user_js = r#"(() => { const el = document.querySelector('input[type="email"], input[name*="user"], input[name*="email"], input[type="text"]'); if (el) { el.focus(); return true; } return false; })()"#;
        let user_ok = cdp
            .call(
                Some(&sid),
                "Runtime.evaluate",
                json!({ "expression": focus_user_js, "returnByValue": true }),
            )
            .await?
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if user_ok {
            let _ = cdp
                .call(Some(&sid), "Input.insertText", json!({ "text": username }))
                .await;
        }

        let focus_pass_js = r#"(() => { const el = document.querySelector('input[type="password"]'); if (el) { el.focus(); return true; } return false; })()"#;
        let pass_ok = cdp
            .call(
                Some(&sid),
                "Runtime.evaluate",
                json!({ "expression": focus_pass_js, "returnByValue": true }),
            )
            .await?
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if pass_ok {
            let _ = cdp
                .call(Some(&sid), "Input.insertText", json!({ "text": secret }))
                .await;
        }

        // Manual zeroization of in-memory credential buffers.
        unsafe {
            username.as_bytes_mut().fill(0);
            secret.as_bytes_mut().fill(0);
        }
        drop(username);
        drop(secret);

        Ok(json!({ "status": "filled", "domain": domain }))
    }

    pub async fn set_control_mode(&self, tenant_id: &str, mode: ControlMode) {
        let mut guard = self.sessions.lock().await;
        if let Some(sess) = guard.get_mut(tenant_id) {
            sess.control_mode = mode;
            sess.last_activity = Instant::now();
            sess.agent_step = match mode {
                ControlMode::Agent => "Aegis operando".to_string(),
                ControlMode::User => "Control manual del usuario".to_string(),
                ControlMode::WaitingUserTakeover => "Esperando acción del usuario".to_string(),
            };
        }
        drop(guard);
        self.broadcast_state(tenant_id).await;
    }

    pub async fn new_tab(&self, tenant_id: &str, url: Option<&str>) -> Result<()> {
        self.ensure_session(tenant_id).await?;
        let raw_target = url.map(str::trim).unwrap_or("");
        let target_url = if raw_target.is_empty() || raw_target == "about:blank" {
            "about:blank".to_string()
        } else {
            guards::validate_user_navigation_url(raw_target).map_err(|e| anyhow!(e))?
        };
        let cdp = {
            let guard = self.sessions.lock().await;
            let sess = guard
                .get(tenant_id)
                .ok_or_else(|| anyhow!("Sesión no encontrada"))?;
            Arc::clone(&sess.cdp)
        };
        let (target_id, session_id) = cdp.create_and_attach_tab(&target_url).await?;
        let mut guard = self.sessions.lock().await;
        if let Some(sess) = guard.get_mut(tenant_id) {
            let tab_id = format!("tab-{}", sess.tabs.len() + 1);
            sess.tabs.push(BrowserTabSummary {
                tab_id: tab_id.clone(),
                target_id,
                session_id,
                url: target_url,
                title: "Nueva pestaña".to_string(),
            });
            sess.active_tab_id = Some(tab_id);
            sess.screencast_started = false;
        }
        drop(guard);
        self.broadcast_state(tenant_id).await;
        self.start_screencast_if_needed(tenant_id).await;
        Ok(())
    }

    pub async fn switch_tab(&self, tenant_id: &str, tab_id: &str) {
        let mut guard = self.sessions.lock().await;
        if let Some(sess) = guard.get_mut(tenant_id) {
            if sess.tabs.iter().any(|t| t.tab_id == tab_id) {
                sess.active_tab_id = Some(tab_id.to_string());
                sess.screencast_started = false;
            }
        }
        drop(guard);
        self.broadcast_state(tenant_id).await;
        self.start_screencast_if_needed(tenant_id).await;
    }

    pub async fn close_tab(&self, tenant_id: &str, tab_id: &str) {
        let (cdp, target_id, restart_screencast) = {
            let mut guard = self.sessions.lock().await;
            let Some(sess) = guard.get_mut(tenant_id) else {
                return;
            };
            let Some(idx) = sess.tabs.iter().position(|t| t.tab_id == tab_id) else {
                return;
            };
            let removed = sess.tabs.remove(idx);
            let mut restart = false;
            if sess.active_tab_id.as_deref() == Some(tab_id) {
                sess.active_tab_id = sess.tabs.first().map(|t| t.tab_id.clone());
                if sess.active_tab_id.is_some() {
                    sess.screencast_started = false;
                    restart = true;
                }
            }
            (Arc::clone(&sess.cdp), removed.target_id, restart)
        };
        let _ = cdp
            .call(None, "Target.closeTarget", json!({ "targetId": target_id }))
            .await;
        self.broadcast_state(tenant_id).await;
        if restart_screencast {
            self.start_screencast_if_needed(tenant_id).await;
        }
    }

    pub async fn dispatch_user_input(
        &self,
        tenant_id: &str,
        method: &str,
        params: Value,
    ) -> Result<()> {
        let (cdp, sid) = {
            let mut guard = self.sessions.lock().await;
            let sess = guard
                .get_mut(tenant_id)
                .ok_or_else(|| anyhow!("No hay sesión de navegador"))?;
            if sess.control_mode != ControlMode::User {
                return Err(anyhow!(
                    "Tomá el control del navegador antes de interactuar"
                ));
            }
            sess.last_activity = Instant::now();
            let sid = sess
                .active_tab_id
                .as_ref()
                .and_then(|id| sess.tabs.iter().find(|t| &t.tab_id == id))
                .map(|t| t.session_id.clone())
                .ok_or_else(|| anyhow!("No hay pestaña activa"))?;
            (Arc::clone(&sess.cdp), sid)
        };
        cdp.call(Some(&sid), method, params).await?;
        Ok(())
    }

    /// Cleanly kills all child Chromium processes during server shutdown.
    pub async fn shutdown(&self) {
        let mut guard = self.sessions.lock().await;
        for (tid, mut sess) in guard.drain() {
            info!(tenant = %tid, "Closing Chromium process on shutdown");
            if let Err(e) = sess.child.kill().await {
                warn!(tenant = %tid, error = %e, "Failed to kill Chromium child");
            }
        }
    }
}
