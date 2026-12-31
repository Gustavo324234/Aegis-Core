use super::*;

pub struct WhatsAppManager {
    http_client: Arc<reqwest::Client>,
    data_dir: PathBuf,
    http_port: u16,
    bridge_port: u16,
    bridge_url: String,
    shared_secret: String,
    bridge_dir: Option<PathBuf>,
    child: Mutex<Option<tokio::process::Child>>,
    start_lock: Mutex<()>,
    send_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl WhatsAppManager {
    pub fn new(http_client: Arc<reqwest::Client>, data_dir: PathBuf, http_port: u16) -> Self {
        let bridge_port = std::env::var("AEGIS_WHATSAPP_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or_else(|| http_port.saturating_add(10));

        let bridge_url = std::env::var("AEGIS_WHATSAPP_BRIDGE_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("http://127.0.0.1:{}", bridge_port));

        let wa_root = data_dir.join("whatsapp");
        let _ = std::fs::create_dir_all(&wa_root);
        let shared_secret = Self::load_or_create_secret(&wa_root);
        let bridge_dir = Self::discover_bridge_dir(&data_dir);

        if let Some(ref dir) = bridge_dir {
            info!(
                bridge_dir = %dir.display(),
                bridge_url = %bridge_url,
                "WhatsAppManager initialized"
            );
        } else {
            warn!("WhatsAppManager: tools/whatsapp_bridge not found; local QR bridge disabled until configured.");
        }

        Self {
            http_client,
            data_dir,
            http_port,
            bridge_port,
            bridge_url,
            shared_secret,
            bridge_dir,
            child: Mutex::new(None),
            start_lock: Mutex::new(()),
            send_locks: Mutex::new(HashMap::new()),
        }
    }

    fn load_or_create_secret(wa_root: &Path) -> String {
        if let Ok(env_secret) = std::env::var("AEGIS_WHATSAPP_SECRET") {
            if !env_secret.trim().is_empty() {
                return env_secret.trim().to_string();
            }
        }
        let secret_file = wa_root.join(".bridge_secret");
        if let Ok(existing) = std::fs::read_to_string(&secret_file) {
            let trimmed = existing.trim();
            if trimmed.len() >= 16 {
                return trimmed.to_string();
            }
        }
        let fresh = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let _ = crate::enclave::write_secret_file(&secret_file, fresh.as_bytes());
        fresh
    }

    fn discover_bridge_dir(data_dir: &Path) -> Option<PathBuf> {
        if let Ok(explicit) = std::env::var("AEGIS_WHATSAPP_BRIDGE_DIR") {
            let p = PathBuf::from(explicit.trim());
            if p.join("index.mjs").exists() {
                return Some(p);
            }
        }

        let mut candidates = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("tools").join("whatsapp_bridge"));
            if let Some(parent) = cwd.parent() {
                candidates.push(parent.join("tools").join("whatsapp_bridge"));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            for anc in exe.ancestors().take(5) {
                candidates.push(anc.join("tools").join("whatsapp_bridge"));
            }
        }
        candidates.push(data_dir.join("whatsapp_bridge"));

        candidates
            .into_iter()
            .find(|p| p.join("index.mjs").exists())
    }

    pub(crate) async fn tenant_send_lock(&self, tenant_id: &str) -> Arc<Mutex<()>> {
        let mut map = self.send_locks.lock().await;
        map.entry(tenant_id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub(crate) async fn is_bridge_healthy(&self) -> bool {
        let url = format!("{}/health", self.bridge_url);
        match self
            .http_client
            .get(&url)
            .timeout(std::time::Duration::from_millis(600))
            .send()
            .await
        {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    pub async fn ensure_bridge_running(&self) -> Result<()> {
        if self.is_bridge_healthy().await {
            return Ok(());
        }

        let _guard = self.start_lock.lock().await;
        if self.is_bridge_healthy().await {
            return Ok(());
        }

        let bridge_dir = self.bridge_dir.as_ref().ok_or_else(|| {
            anyhow!(
                "No se encontró `tools/whatsapp_bridge/index.mjs`. Configurá `AEGIS_WHATSAPP_BRIDGE_DIR`."
            )
        })?;
        if !bridge_dir.join("node_modules").exists() {
            return Err(anyhow!(
                "Faltan dependencias en `tools/whatsapp_bridge`. Ejecutá `npm install` dentro de {}.",
                bridge_dir.display()
            ));
        }

        let wa_sessions_dir = self.data_dir.join("whatsapp");
        tokio::fs::create_dir_all(&wa_sessions_dir).await?;

        let mut child_guard = self.child.lock().await;
        if let Some(ref mut existing) = *child_guard {
            if let Ok(None) = existing.try_wait() {
                // Process exists, wait briefly for health
            } else {
                *child_guard = None;
            }
        }

        if child_guard.is_none() {
            let node_bin = std::env::var("AEGIS_NODE_BIN").unwrap_or_else(|_| "node".to_string());
            let logs_dir = self.data_dir.join("logs");
            let _ = std::fs::create_dir_all(&logs_dir);
            let log_file_opt = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs_dir.join("whatsapp_bridge.log"))
                .ok();
            let (stdout_cfg, stderr_cfg) = match log_file_opt {
                Some(file) => match file.try_clone() {
                    Ok(err_file) => (
                        std::process::Stdio::from(file),
                        std::process::Stdio::from(err_file),
                    ),
                    Err(_) => (std::process::Stdio::from(file), std::process::Stdio::null()),
                },
                None => (std::process::Stdio::null(), std::process::Stdio::null()),
            };

            let mut cmd = tokio::process::Command::new(&node_bin);
            cmd.arg("index.mjs")
                .current_dir(bridge_dir)
                .env("WA_BRIDGE_PORT", self.bridge_port.to_string())
                .env("ANK_HTTP_PORT", self.http_port.to_string())
                .env("WA_BRIDGE_SECRET", &self.shared_secret)
                .env("WA_DATA_DIR", wa_sessions_dir.to_string_lossy().as_ref())
                .stdin(std::process::Stdio::null())
                .stdout(stdout_cfg)
                .stderr(stderr_cfg)
                .kill_on_drop(true);

            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

            let spawned = cmd.spawn().map_err(|e| {
                anyhow!(
                    "No se pudo iniciar Node.js para WhatsApp ({}). Verificá que `node` esté instalado: {}",
                    node_bin,
                    e
                )
            })?;
            *child_guard = Some(spawned);
        }
        drop(child_guard);

        for _ in 0..32 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if self.is_bridge_healthy().await {
                info!(bridge_url = %self.bridge_url, "WhatsApp bridge sidecar started cleanly");
                return Ok(());
            }
        }

        Err(anyhow!(
            "El bridge de WhatsApp tardó demasiado en responder en {}",
            self.bridge_url
        ))
    }

    /// CORE-403: Detiene limpiamente el subproceso del bridge Node.js durante el apagado.
    pub async fn shutdown(&self) {
        let child_opt = {
            let mut guard = self.child.lock().await;
            guard.take()
        };
        if let Some(mut child) = child_opt {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await;
        }
    }

    /// Starts the local bridge automatically on boot if any tenant has already paired a QR session.
    pub async fn auto_start_if_paired(&self) {
        let wa_dir = self.data_dir.join("whatsapp");
        let Ok(mut entries) = tokio::fs::read_dir(&wa_dir).await else {
            return;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let creds = entry.path().join("auth").join("creds.json");
            if creds.exists() {
                if let Err(e) = self.ensure_bridge_running().await {
                    warn!("WhatsApp auto-start skipped: {}", e);
                }
                break;
            }
        }
    }

    pub(crate) async fn bridge_request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        timeout_secs: u64,
    ) -> Result<Value> {
        let url = format!("{}{}", self.bridge_url, path);
        let mut req = self
            .http_client
            .request(method, &url)
            .bearer_auth(&self.shared_secret)
            .timeout(std::time::Duration::from_secs(timeout_secs));
        if let Some(payload) = body {
            req = req.json(payload);
        }

        let resp = req.send().await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let json_val: Value = serde_json::from_str(&text)
            .unwrap_or_else(|_| json!({ "error": "invalid_json", "message": text }));

        if !status.is_success() {
            let msg = json_val["message"]
                .as_str()
                .or_else(|| json_val["error"].as_str())
                .unwrap_or("Error en bridge de WhatsApp");
            if let Some(candidates) = json_val.get("candidates").filter(|c| c.is_array()) {
                return Err(anyhow!(
                    "{}. Coincidencias encontradas: {}",
                    msg,
                    candidates
                ));
            }
            return Err(anyhow!("{}", msg));
        }

        Ok(json_val)
    }

    pub async fn get_status(
        &self,
        tenant_id: &str,
        session_key: &str,
        ensure_if_creds: bool,
    ) -> Result<Value> {
        crate::enclave::validate_tenant_id(tenant_id)?;
        let (require_confirmation, rate_usage, pending) = {
            let db = TenantDB::open(tenant_id, session_key)?;
            (
                get_require_confirmation(&db),
                get_rate_usage(&db),
                list_pending_messages(&db),
            )
        };

        let creds_path = self
            .data_dir
            .join("whatsapp")
            .join(tenant_id)
            .join("auth")
            .join("creds.json");
        let has_saved_session = creds_path.exists();

        if ensure_if_creds && has_saved_session && !self.is_bridge_healthy().await {
            let _ = self.ensure_bridge_running().await;
        }

        let bridge_state = if self.is_bridge_healthy().await {
            self.bridge_request(
                reqwest::Method::GET,
                &format!("/status?tenant={}", urlencoding::encode(tenant_id)),
                None,
                5,
            )
            .await
            .unwrap_or_else(|e| {
                json!({
                    "status": "disconnected",
                    "connected": false,
                    "last_error": e.to_string(),
                })
            })
        } else {
            json!({
                "status": "disconnected",
                "connected": false,
                "bridge_running": false,
            })
        };

        let bridge_available = self
            .bridge_dir
            .as_ref()
            .map(|p| p.join("node_modules").exists())
            .unwrap_or(false);

        Ok(json!({
            "bridge_available": bridge_available,
            "has_saved_session": has_saved_session,
            "require_confirmation": require_confirmation,
            "rate_usage": rate_usage,
            "pending_messages": pending,
            "connection": bridge_state,
        }))
    }

    pub async fn connect(&self, tenant_id: &str) -> Result<Value> {
        self.ensure_bridge_running().await?;
        self.bridge_request(
            reqwest::Method::POST,
            "/connect",
            Some(&json!({ "tenant": tenant_id })),
            10,
        )
        .await
    }

    pub async fn disconnect(&self, tenant_id: &str, logout: bool) -> Result<Value> {
        crate::enclave::validate_tenant_id(tenant_id)?;
        if !self.is_bridge_healthy().await {
            if logout {
                let wa_root = self.data_dir.join("whatsapp");
                let auth_dir = wa_root.join(tenant_id).join("auth");
                if let (Ok(root_canon), Ok(dir_canon)) =
                    (wa_root.canonicalize(), auth_dir.canonicalize())
                {
                    if dir_canon.starts_with(&root_canon) {
                        let _ = tokio::fs::remove_dir_all(&dir_canon).await;
                    }
                }
            }
            return Ok(json!({
                "status": if logout { "logged_out" } else { "disconnected" },
                "connected": false,
            }));
        }
        self.bridge_request(
            reqwest::Method::POST,
            "/disconnect",
            Some(&json!({ "tenant": tenant_id, "logout": logout })),
            8,
        )
        .await
    }

    pub async fn list_chats(
        &self,
        tenant_id: &str,
        search: Option<&str>,
        limit: usize,
    ) -> Result<Value> {
        self.ensure_bridge_running().await?;
        let url = format!(
            "/chats?tenant={}&search={}&limit={}",
            urlencoding::encode(tenant_id),
            urlencoding::encode(search.unwrap_or("")),
            limit.clamp(1, 50)
        );
        self.bridge_request(reqwest::Method::GET, &url, None, 8)
            .await
    }

    pub async fn read_messages(&self, tenant_id: &str, chat: &str, limit: usize) -> Result<Value> {
        let trimmed = chat.trim();
        if trimmed.is_empty() {
            return Err(anyhow!(
                "Indicá el nombre del chat, contacto o número a leer."
            ));
        }
        self.ensure_bridge_running().await?;
        let url = format!(
            "/messages?tenant={}&chat={}&limit={}",
            urlencoding::encode(tenant_id),
            urlencoding::encode(trimmed),
            limit.clamp(1, 50)
        );
        self.bridge_request(reqwest::Method::GET, &url, None, 8)
            .await
    }

    pub async fn read_messages_with_aliases(
        &self,
        tenant_id: &str,
        session_key: &str,
        chat: &str,
        limit: usize,
    ) -> Result<Value> {
        let trimmed = chat.trim();
        if trimmed.is_empty() {
            return Err(anyhow!(
                "Indicá el nombre del chat, contacto o número a leer."
            ));
        }
        let resolved_alias = TenantDB::open(tenant_id, session_key)
            .ok()
            .and_then(|db| resolve_contact_alias(&db, trimmed));
        let query = resolved_alias
            .as_ref()
            .map(|a| a.target.as_str())
            .unwrap_or(trimmed);
        let mut res = self.read_messages(tenant_id, query, limit).await?;
        if let Some(alias) = resolved_alias {
            if let Some(obj) = res.as_object_mut() {
                obj.insert(
                    "resolved_alias".to_string(),
                    json!({
                        "alias": alias.alias,
                        "target": alias.target,
                        "note": alias.note,
                    }),
                );
            }
        }
        Ok(res)
    }

    pub async fn list_contacts(
        &self,
        tenant_id: &str,
        session_key: &str,
        search: Option<&str>,
        limit: usize,
    ) -> Result<Value> {
        let q = search.map(normalize_alias_key).unwrap_or_default();
        let saved_aliases: Vec<WhatsAppContactAlias> = {
            let db = TenantDB::open(tenant_id, session_key)?;
            list_contact_aliases(&db)
                .into_iter()
                .filter(|a| {
                    if q.is_empty() {
                        return true;
                    }
                    normalize_alias_key(&a.alias).contains(&q)
                        || a.target.contains(search.unwrap_or("").trim())
                        || a.note
                            .as_deref()
                            .map(normalize_alias_key)
                            .map(|n| n.contains(&q))
                            .unwrap_or(false)
                })
                .collect()
        };

        let mut bridge_contacts = Value::Array(vec![]);
        let mut bridge_connected = false;
        let mut total_bridge_contacts = 0usize;

        if self.ensure_bridge_running().await.is_ok() {
            let url = format!(
                "/contacts?tenant={}&search={}&limit={}",
                urlencoding::encode(tenant_id),
                urlencoding::encode(search.unwrap_or("")),
                limit.clamp(1, 100)
            );
            if let Ok(data) = self
                .bridge_request(reqwest::Method::GET, &url, None, 8)
                .await
            {
                bridge_connected = data["connected"].as_bool().unwrap_or(false);
                total_bridge_contacts = data["total_contacts"].as_u64().unwrap_or(0) as usize;
                if data["contacts"].is_array() {
                    bridge_contacts = data["contacts"].clone();
                }
            }
        }

        Ok(json!({
            "saved_aliases": saved_aliases,
            "bridge_connected": bridge_connected,
            "total_bridge_contacts": total_bridge_contacts,
            "bridge_contacts": bridge_contacts,
        }))
    }

    /// Sends or queues a WhatsApp message according to `require_confirmation`,
    /// always enforcing the anti-spam rate limiter before actual delivery.
    pub async fn send_or_queue_message(
        &self,
        tenant_id: &str,
        session_key: &str,
        to: &str,
        text: &str,
    ) -> Result<Value> {
        let clean_to = to.trim();
        let clean_text = text.trim();
        if clean_to.is_empty() || clean_text.is_empty() {
            return Err(anyhow!("Falta destinatario (`to`) o mensaje (`message`)."));
        }

        let matched_alias = TenantDB::open(tenant_id, session_key)
            .ok()
            .and_then(|db| resolve_contact_alias(&db, clean_to));
        let bridge_target = matched_alias
            .as_ref()
            .map(|a| a.target.as_str())
            .unwrap_or(clean_to);

        self.ensure_bridge_running().await?;

        // Check connection & resolve canonical target (phone/name -> JID + display label)
        let status_snap = self
            .bridge_request(
                reqwest::Method::GET,
                &format!("/status?tenant={}", urlencoding::encode(tenant_id)),
                None,
                5,
            )
            .await?;
        if !status_snap["connected"].as_bool().unwrap_or(false) {
            return Err(anyhow!(
                "WhatsApp no está conectado todavía. Pedile al usuario que escanee el QR en Settings → Cuentas Conectadas."
            ));
        }

        let resolved = self
            .bridge_request(
                reqwest::Method::POST,
                "/resolve",
                Some(&json!({ "tenant": tenant_id, "to": bridge_target })),
                8,
            )
            .await?;
        let to_jid = resolved["jid"]
            .as_str()
            .unwrap_or(bridge_target)
            .to_string();
        let bridge_label = resolved["label"]
            .as_str()
            .unwrap_or(bridge_target)
            .to_string();
        let label = match &matched_alias {
            Some(alias) if bridge_label.starts_with('+') || bridge_label == bridge_target => {
                format!("{} ({})", alias.alias, alias.target)
            }
            Some(alias) => format!("{} ({})", bridge_label, alias.alias),
            None => bridge_label,
        };

        let require_conf = {
            let db = TenantDB::open(tenant_id, session_key)?;
            get_require_confirmation(&db)
        };

        if require_conf {
            let pending = {
                let db = TenantDB::open(tenant_id, session_key)?;
                // Verify rate limit wasn't already hit before queuing
                if let Err(reason) = check_rate_limit(&db, &to_jid, clean_text) {
                    return Err(anyhow!(reason));
                }
                let pending = queue_pending_message(&db, clean_to, &to_jid, &label, clean_text)?;
                let _ = db.create_proactive_proposal(
                    "send_whatsapp",
                    &format!("Enviar WhatsApp a {}", pending.recipient_label),
                    "Confirmación requerida antes de enviar",
                    &json!({
                        "pending_wa_id": pending.id,
                        "to_jid": pending.to_jid,
                        "text": pending.text,
                    })
                    .to_string(),
                    1.0,
                    "whatsapp_outbound",
                );
                pending
            };
            return Ok(json!({
                "status": "confirmation_required",
                "require_confirmation": true,
                "pending_id": pending.id,
                "to_jid": pending.to_jid,
                "recipient_label": pending.recipient_label,
                "text": pending.text,
                "instruction": "Mostrá al usuario el destinatario y el texto exacto y pedí confirmación explícita. Si confirma, llamá action='confirm_send'. Si cancela, llamá action='cancel_pending'."
            }));
        }

        self.deliver_with_rate_limit(tenant_id, session_key, &to_jid, &label, clean_text)
            .await
    }

    pub async fn confirm_pending_and_send(
        &self,
        tenant_id: &str,
        session_key: &str,
        pending_id: Option<&str>,
    ) -> Result<Value> {
        let lock = self.tenant_send_lock(tenant_id).await;
        let _guard = lock.lock().await;

        self.ensure_bridge_running().await?;

        // Check connection & rate limit BEFORE removing draft if blocked by transient rate limit
        let status_snap = self
            .bridge_request(
                reqwest::Method::GET,
                &format!("/status?tenant={}", urlencoding::encode(tenant_id)),
                None,
                5,
            )
            .await?;
        if !status_snap["connected"].as_bool().unwrap_or(false) {
            return Err(anyhow!(
                "WhatsApp no está conectado. Reconectá el QR antes de enviar."
            ));
        }

        let item = {
            let db = TenantDB::open(tenant_id, session_key)?;
            let list = list_pending_messages(&db);
            let candidate =
                match pending_id.map(str::trim).filter(|s| !s.is_empty()) {
                    Some(id) => list.iter().find(|i| i.id == id).cloned().ok_or_else(|| {
                        anyhow!("No existe un borrador pendiente con id '{}'.", id)
                    })?,
                    None if list.len() == 1 => list[0].clone(),
                    None if list.is_empty() => {
                        return Err(anyhow!("No hay ningún mensaje pendiente de confirmación."));
                    }
                    None => {
                        return Err(anyhow!(
                            "Hay {} mensajes pendientes ({}). Indicá el pending_id a confirmar.",
                            list.len(),
                            list.iter()
                                .map(|i| i.id.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                };
            if let Err(reason) = check_rate_limit(&db, &candidate.to_jid, &candidate.text) {
                return Err(anyhow!(reason));
            }
            candidate
        };

        let sent = self
            .bridge_request(
                reqwest::Method::POST,
                "/send",
                Some(&json!({
                    "tenant": tenant_id,
                    "to": item.to_jid,
                    "text": item.text,
                })),
                12,
            )
            .await;

        match sent {
            Ok(res) => {
                if let Ok(db) = TenantDB::open(tenant_id, session_key) {
                    let _ = take_pending_message(&db, Some(&item.id));
                    let _ = record_outbound_send(&db, &item.to_jid, &item.text);
                }
                Ok(json!({
                    "status": "sent",
                    "confirmed_id": item.id,
                    "to_jid": item.to_jid,
                    "recipient_label": item.recipient_label,
                    "text": item.text,
                    "bridge_response": res,
                }))
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) async fn deliver_with_rate_limit(
        &self,
        tenant_id: &str,
        session_key: &str,
        to_jid: &str,
        recipient_label: &str,
        text: &str,
    ) -> Result<Value> {
        let lock = self.tenant_send_lock(tenant_id).await;
        let _guard = lock.lock().await;

        {
            let db = TenantDB::open(tenant_id, session_key)?;
            if let Err(reason) = check_rate_limit(&db, to_jid, text) {
                return Err(anyhow!(reason));
            }
        }

        let res = self
            .bridge_request(
                reqwest::Method::POST,
                "/send",
                Some(&json!({
                    "tenant": tenant_id,
                    "to": to_jid,
                    "text": text,
                })),
                12,
            )
            .await?;

        {
            let db = TenantDB::open(tenant_id, session_key)?;
            let _ = record_outbound_send(&db, to_jid, text);
        }

        Ok(json!({
            "status": "sent",
            "to_jid": to_jid,
            "recipient_label": recipient_label,
            "text": text,
            "bridge_response": res,
        }))
    }

    pub fn verify_bridge_secret(&self, auth_header: &str) -> bool {
        let token = auth_header
            .trim()
            .strip_prefix("Bearer ")
            .unwrap_or("")
            .trim();
        !self.shared_secret.is_empty()
            && crate::telegram::constant_time_eq(&self.shared_secret, token)
    }
}
