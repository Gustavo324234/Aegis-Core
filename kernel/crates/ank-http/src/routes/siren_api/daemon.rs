use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use axum::{extract::State, http::header, response::IntoResponse, Json};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

const DESKTOP_VOICE_DAEMON_PY: &str =
    include_str!("../../../../../../tools/desktop_voice/aegis_voice_daemon.py");

#[derive(Deserialize)]
pub struct DaemonInstallerBody {
    #[serde(default)]
    pub base_url: Option<String>,
}

pub(super) async fn download_desktop_daemon_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/x-python; charset=utf-8")],
        DESKTOP_VOICE_DAEMON_PY,
    )
}

fn sanitize_installer_base_url(raw: Option<&str>, fallback_port: u16) -> String {
    if let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) {
        let clean = candidate.trim_end_matches('/');
        let valid_scheme = clean.starts_with("http://") || clean.starts_with("https://");
        let safe_chars = clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_'));
        if valid_scheme && safe_chars && clean.len() <= 200 {
            return clean.to_string();
        }
    }
    format!("http://127.0.0.1:{}", fallback_port)
}

pub(super) async fn generate_desktop_daemon_installer(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<DaemonInstallerBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let base_url = sanitize_installer_base_url(req.base_url.as_deref(), state.config.port);
    let (token, _) = state.session_store.issue_with_ttl(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
        7 * 86_400,
    );

    let cfg_json = json!({
        "url": base_url,
        "tenant": auth.tenant_id,
        "token": token,
    })
    .to_string();
    let cfg_b64 = base64::engine::general_purpose::STANDARD.encode(cfg_json.as_bytes());

    let ps_cmd = "$ErrorActionPreference = 'Stop'; \
$cfgJson = [System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String($env:AEGIS_CFG_B64)); \
$cfg = $cfgJson | ConvertFrom-Json; \
if (-not (Get-Command python -ErrorAction SilentlyContinue)) { Write-Host '[ERROR] Python 3 no esta instalado.' -ForegroundColor Red; exit 1 }; \
Write-Host 'Instalando dependencias de audio (sounddevice, websockets)...' -ForegroundColor Cyan; \
python -m pip install --quiet sounddevice websockets; \
$dir = Join-Path $env:LOCALAPPDATA 'AegisVoice'; \
New-Item -ItemType Directory -Force -Path $dir | Out-Null; \
Write-Host 'Descargando asistente desde Aegis...' -ForegroundColor Cyan; \
Invoke-WebRequest -UseBasicParsing -Uri ($cfg.url + '/api/siren/desktop-daemon/script') -OutFile (Join-Path $dir 'aegis_voice_daemon.py'); \
$sec = Read-Host 'Opcional - Clave de tu usuario Aegis para reconectar tras reiniciar Windows (Enter para activar ahora)' -AsSecureString; \
$pw = [System.Net.NetworkCredential]::new('', $sec).Password; \
if (-not [string]::IsNullOrWhiteSpace($pw)) { $cfg | Add-Member -Force -NotePropertyName passphrase -NotePropertyValue $pw }; \
[System.IO.File]::WriteAllText((Join-Path $dir 'config.json'), ($cfg | ConvertTo-Json -Compress), [System.Text.UTF8Encoding]::new($false)); \
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*aegis_voice_daemon.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }; \
python (Join-Path $dir 'aegis_voice_daemon.py') --config (Join-Path $dir 'config.json') --install-startup; \
$pyw = (Get-Command pythonw -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1); \
if ($pyw) { Start-Process -FilePath $pyw -ArgumentList @((Join-Path $dir 'aegis_voice_daemon.py'), '--config', (Join-Path $dir 'config.json')) -WindowStyle Hidden } else { Start-Process -FilePath 'python' -ArgumentList @((Join-Path $dir 'aegis_voice_daemon.py'), '--config', (Join-Path $dir 'config.json')) -WindowStyle Hidden }; \
Start-Sleep -Seconds 2; \
Write-Host 'Listo! Aegis ya te escucha en segundo plano (podes cerrar esta ventana).' -ForegroundColor Green";

    let bat_script = format!(
        "@echo off\r\nsetlocal\r\nset \"AEGIS_CFG_B64={}\"\r\npowershell -NoProfile -ExecutionPolicy Bypass -Command \"{}\"\r\necho.\r\npause\r\n",
        cfg_b64, ps_cmd
    );

    let safe_tenant: String = auth
        .tenant_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let filename = format!("activar-voz-aegis-{}.bat", safe_tenant);

    Ok(Json(json!({
        "filename": filename,
        "script": bat_script,
    })))
}
