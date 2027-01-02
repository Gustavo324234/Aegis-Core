//! Cognitive Router v3 — Phase 5 (`CORE-518`):
//! Universal opt-in `CliHarnessDriver` invoking authenticated local CLI coding
//! harnesses (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) via their
//! documented non-interactive flags without ever touching private credentials.

use crate::chal::{
    ChatMessage, DriverStatus, ExecutionError, GenerateStreamResult, Grammar, InferenceDriver,
    SystemError,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

const BUNDLED_HARNESSES_YAML: &str = include_str!("../../../../../config/cli_harnesses.yaml");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessSpec {
    pub id: String,
    pub display_name: String,
    pub binary: String,
    #[serde(default)]
    pub install_package: Option<String>,
    #[serde(default)]
    pub login_args: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub windows_args: Option<Vec<String>>,
    #[serde(default)]
    pub unix_args: Option<Vec<String>>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub tasks: Vec<String>,
}

impl CliHarnessSpec {
    /// Returns OS-specific CLI argument overrides when configured, falling back to `args`.
    pub fn effective_args(&self) -> &[String] {
        #[cfg(windows)]
        if let Some(ref wa) = self.windows_args {
            return wa.as_slice();
        }
        #[cfg(not(windows))]
        if let Some(ref ua) = self.unix_args {
            return ua.as_slice();
        }
        self.args.as_slice()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessStatus {
    pub id: String,
    pub display_name: String,
    pub binary: String,
    pub install_package: Option<String>,
    pub installed: bool,
    pub enabled: bool,
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessInstallResult {
    pub id: String,
    pub binary: String,
    pub package: String,
    pub installed: bool,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHarnessLoginResult {
    pub id: String,
    pub binary: String,
    pub auth_url: Option<String>,
    pub device_code: Option<String>,
    pub message: String,
    pub output: String,
}

fn enabled_store_path() -> PathBuf {
    let base = std::env::var("AEGIS_DATA_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("cli_harnesses_enabled.json")
}

fn enabled_cache() -> &'static RwLock<HashSet<String>> {
    static CACHE: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let loaded = std::fs::read_to_string(enabled_store_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .map(|list| list.into_iter().collect::<HashSet<_>>())
            .unwrap_or_default();
        RwLock::new(loaded)
    })
}

pub fn is_harness_enabled(id: &str) -> bool {
    enabled_cache()
        .read()
        .map(|set| set.contains(id))
        .unwrap_or(false)
}

pub fn set_harness_enabled(id: &str, enabled: bool) -> Result<bool, String> {
    let valid = load_bundled_harness_specs().iter().any(|s| s.id == id);
    if !valid {
        return Err(format!("Unknown CLI harness id: {id}"));
    }
    let snapshot: Vec<String> = {
        let mut guard = enabled_cache()
            .write()
            .map_err(|_| "CLI harness state lock poisoned".to_string())?;
        if enabled {
            guard.insert(id.to_string());
        } else {
            guard.remove(id);
        }
        let mut v: Vec<String> = guard.iter().cloned().collect();
        v.sort();
        v
    };
    let path = enabled_store_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(&snapshot)
        .map_err(|e| format!("Failed to serialize harness state: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to persist harness state: {e}"))?;
    Ok(enabled)
}

fn in_flight_map() -> &'static RwLock<HashMap<String, Arc<AtomicUsize>>> {
    static MAP: OnceLock<RwLock<HashMap<String, Arc<AtomicUsize>>>> = OnceLock::new();
    MAP.get_or_init(|| RwLock::new(HashMap::new()))
}

fn counter_for_harness(id: &str) -> Arc<AtomicUsize> {
    if let Ok(read) = in_flight_map().read() {
        if let Some(counter) = read.get(id) {
            return Arc::clone(counter);
        }
    }
    if let Ok(mut write) = in_flight_map().write() {
        return Arc::clone(
            write
                .entry(id.to_string())
                .or_insert_with(|| Arc::new(AtomicUsize::new(0))),
        );
    }
    Arc::new(AtomicUsize::new(0))
}

/// Returns whether `npm` is available on the host so optional CLI harness
/// installation controls can be hidden on minimal servers without Node.js.
pub fn is_cli_installer_available() -> bool {
    resolve_binary_path("npm").is_some()
}

/// Returns the current number of active subagent runs dispatched to `id`.
pub fn harness_in_flight(id: &str) -> usize {
    counter_for_harness(id).load(Ordering::Acquire)
}

/// RAII guard tracking an active execution slot on a CLI harness.
pub struct HarnessFlightGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for HarnessFlightGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Acquires an active execution slot for `id`, released automatically on drop.
pub fn acquire_harness_flight(id: &str) -> HarnessFlightGuard {
    let counter = counter_for_harness(id);
    counter.fetch_add(1, Ordering::AcqRel);
    HarnessFlightGuard { counter }
}

fn task_tag(task: crate::pcb::TaskType) -> &'static str {
    match task {
        crate::pcb::TaskType::Code => "code",
        crate::pcb::TaskType::Analysis => "analysis",
        crate::pcb::TaskType::Planning => "planning",
        _ => "chat",
    }
}

fn task_priority_rank(task: crate::pcb::TaskType, harness_id: &str) -> usize {
    let order: &[&str] = match task {
        crate::pcb::TaskType::Code => &["codex", "claude", "opencode", "freebuff", "gemini"],
        crate::pcb::TaskType::Planning => &["claude", "gemini", "codex", "opencode", "freebuff"],
        crate::pcb::TaskType::Analysis => &["gemini", "claude", "opencode", "codex", "freebuff"],
        _ => &["gemini", "opencode", "claude", "codex", "freebuff"],
    };
    order
        .iter()
        .position(|id| *id == harness_id)
        .unwrap_or(order.len())
}

const PERMANENT_FAILURE_COOLDOWN: Duration = Duration::from_secs(15 * 60);

fn harness_cooldown_map() -> &'static Mutex<HashMap<String, Instant>> {
    static MAP: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_permanent_cli_failure_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    [
        "unexpected argument",
        "too many arguments",
        "no longer supported",
        "not logged in",
        "login required",
        "please login",
        "authentication failed",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn record_harness_permanent_failure(id: &str) {
    if let Ok(mut map) = harness_cooldown_map().lock() {
        map.insert(id.to_string(), Instant::now() + PERMANENT_FAILURE_COOLDOWN);
    }
}

fn is_harness_in_cooldown(id: &str) -> bool {
    let Ok(mut map) = harness_cooldown_map().lock() else {
        return false;
    };
    let Some(&until) = map.get(id) else {
        return false;
    };
    if Instant::now() < until {
        true
    } else {
        map.remove(id);
        false
    }
}

/// RAII guard that kills the entire spawned process tree on Windows if the
/// stream is dropped before the child process exits cleanly.
struct ChildProcessTreeGuard {
    #[cfg_attr(not(windows), allow(dead_code))]
    pid: Option<u32>,
    completed: bool,
}

impl Drop for ChildProcessTreeGuard {
    fn drop(&mut self) {
        if !self.completed {
            #[cfg(windows)]
            if let Some(pid) = self.pid {
                let _ = std::process::Command::new("taskkill")
                    .args(["/F", "/T", "/PID", &pid.to_string()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

fn rank_harnesses_for_task<F>(
    specs: Vec<CliHarnessSpec>,
    task: crate::pcb::TaskType,
    in_flight_fn: F,
) -> Vec<CliHarnessSpec>
where
    F: Fn(&str) -> usize,
{
    let tag = task_tag(task);
    let mut matching: Vec<CliHarnessSpec> = specs
        .into_iter()
        .filter(|spec| spec.tasks.iter().any(|t| t == tag))
        .collect();
    matching.sort_by_key(|spec| (in_flight_fn(&spec.id), task_priority_rank(task, &spec.id)));
    matching
}

/// Returns all user-enabled, installed CLI harnesses matching `task`, ordered by
/// `(in_flight ASC, task_priority ASC)` for parallel dispatch and CLI-to-CLI failover.
pub fn ordered_enabled_harnesses_for_task(task: crate::pcb::TaskType) -> Vec<CliHarnessSpec> {
    let enabled_installed: Vec<CliHarnessSpec> = load_bundled_harness_specs()
        .into_iter()
        .filter(|spec| {
            is_harness_enabled(&spec.id)
                && !is_harness_in_cooldown(&spec.id)
                && is_binary_in_path(&spec.binary)
        })
        .collect();
    rank_harnesses_for_task(enabled_installed, task, harness_in_flight)
}

/// Returns the best user-enabled, installed CLI harness matching `task`.
pub fn pick_enabled_harness_for_task(task: crate::pcb::TaskType) -> Option<CliHarnessSpec> {
    ordered_enabled_harnesses_for_task(task).into_iter().next()
}

/// Loads the bundled declarative CLI harness definitions cleanly (panic-free).
pub fn load_bundled_harness_specs() -> Vec<CliHarnessSpec> {
    serde_yaml::from_str(BUNDLED_HARNESSES_YAML).unwrap_or_default()
}

/// Resolves `binary` to an executable file on `PATH` without spawning a shell.
pub fn resolve_binary_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();

    for dir in std::env::split_paths(&path_var) {
        #[cfg(windows)]
        {
            if std::path::Path::new(binary).extension().is_none() {
                for ext in &exts {
                    let with_ext = dir.join(format!("{binary}{ext}"));
                    if with_ext.is_file() {
                        return Some(with_ext);
                    }
                }
            } else {
                let candidate = dir.join(binary);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let candidate = dir.join(binary);
            let is_exec = candidate.is_file()
                && candidate
                    .metadata()
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false);
            if is_exec {
                return Some(candidate);
            }
        }
        #[cfg(not(any(windows, unix)))]
        {
            let candidate = dir.join(binary);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let data_dir = std::env::var_os("AEGIS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/var/lib/aegis"));
        let local_candidate = data_dir.join("npm-global").join("bin").join(binary);
        let is_exec = local_candidate.is_file()
            && local_candidate
                .metadata()
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
        if is_exec {
            return Some(local_candidate);
        }
    }
    None
}

/// Checks whether `binary` resolves to an executable file on `PATH` without
/// spawning a shell process.
pub fn is_binary_in_path(binary: &str) -> bool {
    resolve_binary_path(binary).is_some()
}

/// Detects installation status of all bundled CLI harnesses.
pub fn detect_installed_harnesses() -> Vec<CliHarnessStatus> {
    load_bundled_harness_specs()
        .into_iter()
        .map(|spec| CliHarnessStatus {
            installed: is_binary_in_path(&spec.binary),
            enabled: is_harness_enabled(&spec.id),
            id: spec.id,
            display_name: spec.display_name,
            binary: spec.binary,
            install_package: spec.install_package,
            tasks: spec.tasks,
        })
        .collect()
}

/// Extracts the first `https://` URL and optional device code (`XXXX-XXXX`) from CLI output.
pub fn extract_auth_url_and_code(text: &str) -> (Option<String>, Option<String>) {
    let auth_url = text.split_whitespace().find_map(|token| {
        let trimmed = token
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ',' | ';'));
        if trimmed.starts_with("https://") && trimmed.len() > 10 {
            Some(trimmed.to_string())
        } else {
            None
        }
    });
    let device_code = text.split_whitespace().find_map(|token| {
        let trimmed = token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '<' | '>' | '(' | ')' | ',' | ';' | ':' | '.'
            )
        });
        let bytes = trimmed.as_bytes();
        if bytes.len() == 9
            && bytes[4] == b'-'
            && bytes[..4]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && bytes[5..]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            Some(trimmed.to_string())
        } else {
            None
        }
    });
    (auth_url, device_code)
}

/// Starts the official login command for an allow-listed installed CLI harness.
/// On Windows, opens a dedicated interactive console window so TTY-based CLIs
/// (`freebuff`, `gemini`, `codex`, `claude`, `opencode`) can prompt and launch
/// the browser directly without requiring the user to type any command.
pub async fn start_cli_harness_login(id: &str) -> Result<CliHarnessLoginResult, String> {
    let spec = load_bundled_harness_specs()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("Unknown CLI harness id: {id}"))?;

    if !is_binary_in_path(&spec.binary) {
        return Err(format!("CLI harness '{}' is not installed", spec.binary));
    }

    #[cfg(windows)]
    {
        let title = format!("Aegis Login - {}", spec.display_name);
        let mut cmd = Command::new("cmd");
        cmd.arg("/C")
            .arg("start")
            .arg(&title)
            .arg("cmd")
            .arg("/K")
            .arg(&spec.binary)
            .args(&spec.login_args);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open login window for '{}': {e}", spec.binary))?;
        Ok(CliHarnessLoginResult {
            id: spec.id,
            binary: spec.binary,
            auth_url: None,
            device_code: None,
            message: format!(
                "Se abrió la ventana de acceso para {}. Completá el login ahí o en tu navegador y luego cerrala.",
                spec.display_name
            ),
            output: String::new(),
        })
    }

    #[cfg(target_os = "macos")]
    {
        let mut escaped_parts = Vec::with_capacity(1 + spec.login_args.len());
        escaped_parts.push(format!("'{}'", spec.binary.replace('\'', "'\\''")));
        for arg in &spec.login_args {
            escaped_parts.push(format!("'{}'", arg.replace('\'', "'\\''")));
        }
        let script = format!(
            "tell application \"Terminal\" to do script \"{}\"",
            escaped_parts.join(" ")
        );
        let launched = Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if launched.is_ok() {
            return Ok(CliHarnessLoginResult {
                id: spec.id,
                binary: spec.binary,
                auth_url: None,
                device_code: None,
                message: format!(
                    "Se abrió Terminal para iniciar sesión en {}. Completá el acceso y luego cerrala.",
                    spec.display_name
                ),
                output: String::new(),
            });
        }
        start_piped_login(&spec).await
    }

    #[cfg(target_os = "linux")]
    {
        let has_gui =
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
        if has_gui {
            let candidates: &[(&str, &str)] = &[
                ("x-terminal-emulator", "-e"),
                ("gnome-terminal", "--"),
                ("konsole", "-e"),
                ("xfce4-terminal", "-e"),
                ("alacritty", "-e"),
                ("kitty", "--"),
                ("xterm", "-e"),
            ];
            for (term, flag) in candidates {
                if let Some(term_path) = resolve_binary_path(term) {
                    let mut cmd = Command::new(term_path);
                    cmd.arg(flag).arg(&spec.binary).args(&spec.login_args);
                    let launched = cmd
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                    if launched.is_ok() {
                        return Ok(CliHarnessLoginResult {
                            id: spec.id,
                            binary: spec.binary,
                            auth_url: None,
                            device_code: None,
                            message: format!(
                                "Se abrió una terminal para iniciar sesión en {}. Completá el acceso y luego cerrala.",
                                spec.display_name
                            ),
                            output: String::new(),
                        });
                    }
                }
            }
        }
        start_piped_login(&spec).await
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        start_piped_login(&spec).await
    }
}

#[cfg(not(windows))]
async fn start_piped_login(spec: &CliHarnessSpec) -> Result<CliHarnessLoginResult, String> {
    let executable =
        resolve_binary_path(&spec.binary).unwrap_or_else(|| PathBuf::from(&spec.binary));
    let mut cmd = Command::new(executable);
    cmd.args(&spec.login_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}' login: {e}", spec.binary))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    if let Some(out) = stdout {
        let tx_out = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx_out.send(line);
            }
        });
    }
    if let Some(err) = stderr {
        let tx_err = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx_err.send(line);
            }
        });
    }
    drop(tx);

    let mut collected = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(6);
    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(line)) => {
                collected.push_str(&line);
                collected.push('\n');
                let (url, _) = extract_auth_url_and_code(&collected);
                if url.is_some() {
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }

    // Keep the login process alive for up to 3 minutes so the browser callback completes.
    tokio::spawn(async move {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(180), child.wait()).await;
        let _ = child.kill().await;
    });

    let (auth_url, device_code) = extract_auth_url_and_code(&collected);
    let message = if auth_url.is_some() {
        format!(
            "Abrí el enlace para iniciar sesión en {}.",
            spec.display_name
        )
    } else {
        format!(
            "Proceso de login iniciado para {}. Si se abrió tu navegador, completá el acceso ahí.",
            spec.display_name
        )
    };

    Ok(CliHarnessLoginResult {
        id: spec.id.clone(),
        binary: spec.binary.clone(),
        auth_url,
        device_code,
        message,
        output: tail_chars(&collected, 600),
    })
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.trim().to_string()
    } else {
        chars[chars.len() - max_chars..]
            .iter()
            .collect::<String>()
            .trim()
            .to_string()
    }
}

/// Installs an allow-listed bundled CLI harness globally via npm without spawning a shell.
pub async fn install_cli_harness(id: &str) -> Result<CliHarnessInstallResult, String> {
    let spec = load_bundled_harness_specs()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("Unknown CLI harness id: {id}"))?;

    let package = spec
        .install_package
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("CLI harness '{id}' has no configured install_package"))?
        .to_string();

    let npm_bin = resolve_binary_path("npm").ok_or_else(|| {
        "Node.js / npm is not installed on this host. Install Node.js (v20+) on the server to install optional CLI harnesses.".to_string()
    })?;
    let npm_label = npm_bin.display().to_string();

    let mut npm_args: Vec<String> = vec!["install".to_string(), "-g".to_string()];
    #[cfg(not(windows))]
    {
        let data_dir = std::env::var_os("AEGIS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/var/lib/aegis"));
        let prefix_dir = data_dir.join("npm-global");
        if std::fs::create_dir_all(&prefix_dir).is_ok() {
            npm_args.push("--prefix".to_string());
            npm_args.push(prefix_dir.to_string_lossy().into_owned());
        }
    }
    npm_args.push(package.clone());

    let output = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        Command::new(&npm_bin)
            .args(&npm_args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output(),
    )
    .await
    .map_err(|_| format!("Timed out installing {package} after 180s"))?
    .map_err(|e| format!("Failed to spawn {npm_label}: {e}"))?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let tail = tail_chars(&combined, 1000);

    if !output.status.success() {
        return Err(format!(
            "npm install -g {package} failed (exit {:?}): {tail}",
            output.status.code()
        ));
    }

    let installed = is_binary_in_path(&spec.binary);
    Ok(CliHarnessInstallResult {
        id: spec.id,
        binary: spec.binary,
        package,
        installed,
        output: tail,
    })
}

/// Opt-in `InferenceDriver` that streams stdout lines from a configured CLI harness.
#[derive(Debug, Clone)]
pub struct CliHarnessDriver {
    pub spec: CliHarnessSpec,
    pub working_dir: Option<PathBuf>,
    pub primary_workspace_dir: Option<PathBuf>,
}

impl CliHarnessDriver {
    pub fn new(spec: CliHarnessSpec) -> Self {
        Self {
            spec,
            working_dir: None,
            primary_workspace_dir: None,
        }
    }

    pub fn with_working_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.working_dir = dir;
        self
    }

    pub fn with_primary_workspace_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.primary_workspace_dir = dir;
        self
    }

    fn build_prompt(messages: &[ChatMessage]) -> String {
        messages
            .iter()
            .filter_map(|m| m.content.as_deref().map(str::trim))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[async_trait]
impl InferenceDriver for CliHarnessDriver {
    async fn generate_stream(
        &self,
        messages: Vec<ChatMessage>,
        _grammar: Option<Grammar>,
        _tools: Option<Vec<serde_json::Value>>,
    ) -> GenerateStreamResult {
        let raw_prompt = Self::build_prompt(&messages);
        let executable = resolve_binary_path(&self.spec.binary)
            .unwrap_or_else(|| PathBuf::from(&self.spec.binary));
        #[cfg(windows)]
        let is_batch = executable
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            .unwrap_or(false);
        #[cfg(not(windows))]
        let is_batch = false;

        let mut cmd = Command::new(&executable);
        if let Some(ref dir) = self.working_dir {
            if dir.is_dir() {
                cmd.current_dir(dir);
            }
            if let Some(ref primary) = self.primary_workspace_dir {
                if primary.join("Cargo.toml").is_file()
                    && std::env::var_os("CARGO_TARGET_DIR").is_none()
                {
                    cmd.env("CARGO_TARGET_DIR", primary.join("target"));
                }
            }
        }
        cmd.env("GEMINI_CLI_TRUST_WORKSPACE", "true");
        cmd.args(self.spec.effective_args());
        if is_batch {
            // SECURITY (CORE-522): Never pass untrusted prompt text as a CLI argument
            // to Windows `.cmd`/`.bat` wrappers because `cmd.exe` reinterprets shell
            // metacharacters (`&`, `|`, `%VAR%`, `^`, `<`, `>`). Stream via stdin instead.
            cmd.stdin(Stdio::piped());
        } else {
            cmd.arg(&raw_prompt).stdin(Stdio::null());
        }
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            SystemError::HardwareFailure(format!(
                "Failed to spawn CLI harness '{}': {}",
                self.spec.binary, e
            ))
        })?;
        if is_batch {
            if let Some(mut stdin) = child.stdin.take() {
                use tokio::io::AsyncWriteExt as _;
                let _ = stdin.write_all(raw_prompt.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        }
        let tree_guard = ChildProcessTreeGuard {
            pid: child.id(),
            completed: false,
        };
        let stdout = child.stdout.take().ok_or_else(|| {
            SystemError::HardwareFailure(format!(
                "CLI harness '{}' did not expose stdout",
                self.spec.binary
            ))
        })?;
        let stderr_handle = child.stderr.take().map(|err| {
            tokio::spawn(async move {
                let mut acc = String::new();
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if acc.len() < 4000 {
                        acc.push_str(&line);
                        acc.push('\n');
                    }
                }
                acc
            })
        });
        let harness_id = self.spec.id.clone();

        let lines = BufReader::new(stdout).lines();
        let stream = futures_util::stream::unfold(
            (lines, child, stderr_handle, harness_id, 0usize, tree_guard),
            |(mut lines, mut child, stderr_handle, harness_id, emitted, mut tree_guard)| async move {
                match lines.next_line().await {
                    Ok(Some(line)) => Some((
                        Ok(format!("{line}\n")),
                        (
                            lines,
                            child,
                            stderr_handle,
                            harness_id,
                            emitted + 1,
                            tree_guard,
                        ),
                    )),
                    Ok(None) => {
                        let status = child.wait().await;
                        tree_guard.completed = true;
                        let stderr_text = match stderr_handle {
                            Some(h) => h.await.unwrap_or_default(),
                            None => String::new(),
                        };
                        let failed = status.as_ref().map(|s| !s.success()).unwrap_or(false);
                        if emitted == 0 && (failed || !stderr_text.trim().is_empty()) {
                            let tail = tail_chars(&stderr_text, 600);
                            if failed && is_permanent_cli_failure_stderr(&stderr_text) {
                                record_harness_permanent_failure(&harness_id);
                                tracing::warn!(
                                    harness = %harness_id,
                                    cooldown_secs = PERMANENT_FAILURE_COOLDOWN.as_secs(),
                                    exit = ?status.ok().and_then(|s| s.code()),
                                    stderr = %tail,
                                    "CLI harness entered cooldown after permanent failure"
                                );
                            } else {
                                tracing::warn!(
                                    harness = %harness_id,
                                    exit = ?status.ok().and_then(|s| s.code()),
                                    stderr = %tail,
                                    "CLI harness finished with no stdout"
                                );
                            }
                        }
                        None
                    }
                    Err(e) => {
                        let _ = child.kill().await;
                        Some((
                            Err(ExecutionError::Interrupted(format!(
                                "CLI harness stdout error: {e}"
                            ))),
                            (lines, child, stderr_handle, harness_id, emitted, tree_guard),
                        ))
                    }
                }
            },
        );

        Ok(Box::pin(stream))
    }

    async fn get_health_status(&self) -> DriverStatus {
        let installed = is_binary_in_path(&self.spec.binary);
        DriverStatus {
            is_ready: installed && self.spec.enabled,
            vram_usage_bytes: 0,
            active_models: if installed {
                vec![self.spec.id.clone()]
            } else {
                Vec::new()
            },
        }
    }

    async fn load_model(&mut self, _model_id: &str) -> Result<(), SystemError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chal::ChatRole;
    use futures_util::StreamExt;

    #[test]
    fn bundled_harness_specs_load_all_five_opt_in_by_default() {
        let specs = load_bundled_harness_specs();
        assert_eq!(specs.len(), 5);
        for id in ["claude", "opencode", "freebuff", "codex", "gemini"] {
            let spec = specs.iter().find(|s| s.id == id).expect("harness present");
            assert!(!spec.enabled, "harness {id} must be opt-in by default");
            assert!(
                spec.install_package
                    .as_deref()
                    .map(|p| !p.trim().is_empty())
                    .unwrap_or(false),
                "harness {id} must define install_package"
            );
        }
    }

    #[tokio::test]
    async fn install_cli_harness_rejects_unknown_id() {
        let res = install_cli_harness("nonexistent").await;
        assert!(res.is_err());
        assert!(res
            .unwrap_err()
            .contains("Unknown CLI harness id: nonexistent"));
    }

    #[test]
    fn extract_auth_url_and_code_parses_oauth_output() {
        let sample = "Open https://auth.openai.com/codex/device?code=123 and enter ABCD-9876.";
        let (url, code) = extract_auth_url_and_code(sample);
        assert_eq!(
            url.as_deref(),
            Some("https://auth.openai.com/codex/device?code=123")
        );
        assert_eq!(code.as_deref(), Some("ABCD-9876"));
    }

    #[test]
    fn set_harness_enabled_rejects_unknown_id() {
        assert!(set_harness_enabled("unknown-cli", true).is_err());
    }

    #[test]
    fn resolve_binary_path_finds_system_shell_and_rejects_missing() {
        #[cfg(windows)]
        {
            let resolved = resolve_binary_path("cmd").expect("cmd resolved on Windows");
            assert!(
                resolved.extension().is_some(),
                "Windows executable must include extension, got: {resolved:?}"
            );
        }
        #[cfg(not(windows))]
        assert!(resolve_binary_path("sh").is_some());
        assert!(resolve_binary_path("definitely_nonexistent_binary_xyz").is_none());
    }

    #[test]
    fn effective_args_prefers_os_override() {
        let spec = CliHarnessSpec {
            id: "test".to_string(),
            display_name: "Test".to_string(),
            binary: "tool".to_string(),
            install_package: None,
            login_args: vec![],
            args: vec!["default".to_string()],
            windows_args: Some(vec!["win-flag".to_string()]),
            unix_args: Some(vec!["unix-flag".to_string()]),
            enabled: false,
            tasks: vec![],
        };
        #[cfg(windows)]
        assert_eq!(spec.effective_args(), &["win-flag".to_string()]);
        #[cfg(not(windows))]
        assert_eq!(spec.effective_args(), &["unix-flag".to_string()]);
    }

    #[test]
    fn detect_installed_harnesses_reports_all_five_entries() {
        let statuses = detect_installed_harnesses();
        assert_eq!(statuses.len(), 5);
    }

    #[tokio::test]
    async fn cli_harness_driver_streams_subprocess_output() {
        #[cfg(windows)]
        let spec = CliHarnessSpec {
            id: "test-echo".to_string(),
            display_name: "Test Echo".to_string(),
            binary: "cmd".to_string(),
            install_package: None,
            login_args: vec![],
            args: vec!["/C".to_string(), "echo".to_string()],
            windows_args: None,
            unix_args: None,
            enabled: true,
            tasks: vec!["code".to_string()],
        };
        #[cfg(not(windows))]
        let spec = CliHarnessSpec {
            id: "test-echo".to_string(),
            display_name: "Test Echo".to_string(),
            binary: "echo".to_string(),
            install_package: None,
            login_args: vec![],
            args: vec![],
            windows_args: None,
            unix_args: None,
            enabled: true,
            tasks: vec!["code".to_string()],
        };

        let driver = CliHarnessDriver::new(spec);
        let msgs = vec![ChatMessage {
            role: ChatRole::User,
            content: Some("router-v3-ok".to_string()),
            ..Default::default()
        }];
        let mut stream = driver
            .generate_stream(msgs, None, None)
            .await
            .expect("spawn echo");
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            out.push_str(&chunk.expect("chunk ok"));
        }
        assert!(out.contains("router-v3-ok"), "got: {out}");
    }

    #[test]
    fn rank_harnesses_specializes_by_task_and_balances_in_flight() {
        let specs = load_bundled_harness_specs();
        let code_ids: Vec<String> =
            rank_harnesses_for_task(specs.clone(), crate::pcb::TaskType::Code, |_| 0)
                .into_iter()
                .map(|s| s.id)
                .collect();
        assert_eq!(
            &code_ids[..3],
            &[
                "codex".to_string(),
                "claude".to_string(),
                "opencode".to_string()
            ]
        );

        let planning_ids: Vec<String> =
            rank_harnesses_for_task(specs.clone(), crate::pcb::TaskType::Planning, |_| 0)
                .into_iter()
                .map(|s| s.id)
                .collect();
        assert_eq!(
            &planning_ids[..3],
            &[
                "claude".to_string(),
                "gemini".to_string(),
                "codex".to_string()
            ]
        );

        let analysis_ids: Vec<String> =
            rank_harnesses_for_task(specs.clone(), crate::pcb::TaskType::Analysis, |_| 0)
                .into_iter()
                .map(|s| s.id)
                .collect();
        assert_eq!(
            &analysis_ids[..3],
            &[
                "gemini".to_string(),
                "claude".to_string(),
                "opencode".to_string()
            ]
        );

        let balanced_ids: Vec<String> =
            rank_harnesses_for_task(specs, crate::pcb::TaskType::Code, |id| {
                if id == "codex" {
                    1
                } else {
                    0
                }
            })
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(balanced_ids[0], "claude");
        assert_eq!(balanced_ids.last().map(String::as_str), Some("codex"));
    }

    #[test]
    fn empty_tasks_harness_is_excluded_from_ranking() {
        let specs = load_bundled_harness_specs();
        let code_ids: Vec<String> =
            rank_harnesses_for_task(specs, crate::pcb::TaskType::Code, |_| 0)
                .into_iter()
                .map(|s| s.id)
                .collect();
        assert!(!code_ids.iter().any(|id| id == "freebuff"));
    }

    #[test]
    fn detects_permanent_cli_failures_from_stderr() {
        assert!(is_permanent_cli_failure_stderr(
            "error: unexpected argument '--full-auto' found"
        ));
        assert!(is_permanent_cli_failure_stderr(
            "error: too many arguments. Expected 1 argument but got 2."
        ));
        assert!(is_permanent_cli_failure_stderr(
            "This client is no longer supported for Gemini Code Assist for individuals."
        ));
        assert!(is_permanent_cli_failure_stderr(
            "Authentication failed: please login"
        ));
        assert!(!is_permanent_cli_failure_stderr(
            "temporary network timeout, please retry"
        ));
    }

    #[test]
    fn acquire_harness_flight_increments_and_drops() {
        let test_id = "unit-test-flight-guard";
        let baseline = harness_in_flight(test_id);
        {
            let _guard = acquire_harness_flight(test_id);
            assert_eq!(harness_in_flight(test_id), baseline + 1);
        }
        assert_eq!(harness_in_flight(test_id), baseline);
    }

    #[test]
    fn is_cli_installer_available_matches_npm_resolution() {
        assert_eq!(
            is_cli_installer_available(),
            resolve_binary_path("npm").is_some()
        );
    }
}
