use super::super::{summarize_configured_providers, CognitiveHAL};
use crate::pcb::PCB;

impl CognitiveHAL {
    pub(super) async fn exec_provider_module_tool(
        &self,
        name: &str,
        args: serde_json::Value,
        _pid: &str,
        pcb: &PCB,
    ) -> String {
        match name {
            "manage_ai_provider" => {
                let action = args["action"]
                    .as_str()
                    .unwrap_or("list")
                    .trim()
                    .to_lowercase();
                let raw_provider = args["provider"].as_str().unwrap_or("").trim();
                let mut raw_key = args["api_key"].as_str().unwrap_or("").trim().to_string();
                let raw_model = args["model"].as_str().unwrap_or("").trim();
                let raw_url = args["api_url"].as_str().unwrap_or("").trim();
                let set_primary = args["set_primary"].as_bool().unwrap_or(false);

                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let router_opt = self.router_ref.read().await.clone();
                let Some(router_rw) = router_opt else {
                    return "{\"error\":\"router_not_available\"}".to_string();
                };

                if raw_key.is_empty() {
                    if let Some(extracted) =
                        Self::extract_api_key_from_text(&pcb.memory_pointers.l1_instruction)
                    {
                        raw_key = extracted;
                    }
                }

                let provider = Self::infer_provider_from_key_or_text(
                    raw_provider,
                    &raw_key,
                    &pcb.memory_pointers.l1_instruction,
                );

                match action.as_str() {
                    "list" => {
                        let router = router_rw.read().await;
                        let global_keys = router.list_global_keys().await;
                        let tenant_keys = router.list_tenant_keys(tenant_id).await;
                        let catalog_models = router.list_models_for_catalog().await;
                        let providers_summary = summarize_configured_providers(
                            tenant_keys.into_iter().chain(global_keys),
                            &catalog_models,
                        );

                        let agy_enabled = match self.agent_orchestrator.read().await.clone() {
                            Some(orch) => orch.agy_runner.is_enabled(),
                            None => false,
                        };

                        serde_json::json!({
                            "status": "ok",
                            "configured_providers": providers_summary,
                            "total_catalog_models": catalog_models.len(),
                            "antigravity_sdk_enabled": agy_enabled,
                            "hint": "Para ver la lista completa o modelos gratuitos de un proveedor (ej. openrouter), llamá a manage_ai_provider con action='catalog'."
                        })
                        .to_string()
                    }

                    "catalog" => {
                        let free_only = args["free_only"].as_bool().unwrap_or(false);
                        let limit = args["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
                        let filter_provider = if raw_provider.eq_ignore_ascii_case("openroute")
                            || provider.eq_ignore_ascii_case("openroute")
                        {
                            "openrouter"
                        } else if !raw_provider.is_empty() {
                            raw_provider
                        } else {
                            provider.as_str()
                        };

                        let router = router_rw.read().await;
                        let mut matches: Vec<_> = router
                            .list_models_for_catalog()
                            .await
                            .into_iter()
                            .filter(|m| {
                                if !filter_provider.is_empty() {
                                    if filter_provider.eq_ignore_ascii_case("openrouter") {
                                        if !(m.provider == "openrouter"
                                            || (!m.is_local && m.model_id.contains('/')))
                                        {
                                            return false;
                                        }
                                    } else if !m.provider.eq_ignore_ascii_case(filter_provider) {
                                        return false;
                                    }
                                }
                                if free_only {
                                    let is_free = m.free_tier_eligible
                                        || m.model_id.ends_with(":free")
                                        || (m.cost_input_per_mtok == 0.0
                                            && m.cost_output_per_mtok == 0.0
                                            && m.model_id != "openrouter/auto");
                                    if !is_free {
                                        return false;
                                    }
                                }
                                true
                            })
                            .collect();

                        matches.sort_by(|a, b| {
                            let a_free = a.free_tier_eligible || a.model_id.ends_with(":free");
                            let b_free = b.free_tier_eligible || b.model_id.ends_with(":free");
                            b_free
                                .cmp(&a_free)
                                .then_with(|| {
                                    a.cost_input_per_mtok.total_cmp(&b.cost_input_per_mtok)
                                })
                                .then_with(|| a.model_id.cmp(&b.model_id))
                        });

                        let total_matching = matches.len();
                        let models: Vec<serde_json::Value> = matches
                            .into_iter()
                            .take(limit)
                            .map(|m| {
                                let is_free = m.free_tier_eligible
                                    || m.model_id.ends_with(":free")
                                    || (m.cost_input_per_mtok == 0.0
                                        && m.cost_output_per_mtok == 0.0
                                        && m.model_id != "openrouter/auto");
                                serde_json::json!({
                                    "model_id": m.model_id,
                                    "display_name": m.display_name,
                                    "provider": m.provider,
                                    "free": is_free,
                                    "cost_input_per_mtok": m.cost_input_per_mtok,
                                    "cost_output_per_mtok": m.cost_output_per_mtok,
                                    "context_window": m.context_window,
                                    "supports_tools": m.effective_supports_tools(),
                                    "supports_json_mode": m.capabilities().supports_json_mode,
                                    "supports_reasoning": m.capabilities().supports_reasoning,
                                    "supports_vision": m.capabilities().supports_vision,
                                    "tool_use_support": m.tool_use_support,
                                })
                            })
                            .collect();

                        serde_json::json!({
                            "status": "ok",
                            "provider_filter": if filter_provider.is_empty() { serde_json::Value::Null } else { serde_json::Value::String(filter_provider.to_string()) },
                            "free_only": free_only,
                            "total_matching": total_matching,
                            "returned": models.len(),
                            "models": models,
                        })
                        .to_string()
                    }

                    "add" => {
                        let is_free_prompt = pcb
                            .memory_pointers
                            .l1_instruction
                            .to_lowercase()
                            .contains("gratis")
                            || pcb
                                .memory_pointers
                                .l1_instruction
                                .to_lowercase()
                                .contains("free")
                            || pcb
                                .memory_pointers
                                .l1_instruction
                                .to_lowercase()
                                .contains("gratuito")
                            || pcb
                                .memory_pointers
                                .l1_instruction
                                .to_lowercase()
                                .contains("cuenta gratuita");

                        let all_detected = Self::extract_all_api_keys_from_text(
                            &pcb.memory_pointers.l1_instruction,
                        );
                        if all_detected.len() > 1 {
                            let mut added_list = Vec::new();
                            let router = router_rw.read().await;
                            for (p, k) in all_detected {
                                if p.is_empty() {
                                    continue;
                                }
                                if p == "elevenlabs" {
                                    let masked = Self::mask_single_key(&k);
                                    if let Some(session_key) = Self::valid_pcb_session_key(pcb) {
                                        if let Ok(db) =
                                            crate::enclave::TenantDB::open(tenant_id, session_key)
                                        {
                                            let _ = db.set_kv("elevenlabs_api_key", &k);
                                        }
                                    }
                                    added_list.push(serde_json::json!({
                                        "provider": "elevenlabs",
                                        "service": "Siren Voice (TTS)",
                                        "masked_key": masked,
                                    }));
                                    continue;
                                }

                                let (def_m, def_u) = Self::default_model_and_url_for_provider(&p);
                                let discovered =
                                    match crate::router::discovery::fetch_provider_models(
                                        &p,
                                        Some(def_u),
                                        &k,
                                    )
                                    .await
                                    {
                                        Ok(list) if !list.is_empty() => {
                                            list.into_iter().map(|d| d.model_id).collect()
                                        }
                                        _ => vec![def_m.to_string()],
                                    };
                                let masked = Self::mask_single_key(&k);
                                let entry = crate::router::key_pool::ApiKeyEntry {
                                    key_id: uuid::Uuid::new_v4().to_string(),
                                    provider: p.clone(),
                                    api_key: k.clone(),
                                    api_url: Some(def_u.to_string()),
                                    label: Some(format!("Chat ({})", p)),
                                    is_active: true,
                                    rate_limited_until: None,
                                    active_models: Some(discovered.clone()),
                                    is_free_tier: is_free_prompt,
                                };
                                let _ = router.add_tenant_key(tenant_id, entry.clone()).await;
                                if tenant_id == "root" {
                                    let _ = router.add_global_key(entry.clone()).await;
                                }
                                let _ = crate::router::syncer::register_provider_models(
                                    &p,
                                    &discovered,
                                    &router.catalog_ref(),
                                )
                                .await;
                                added_list.push(serde_json::json!({
                                    "provider": p,
                                    "models": discovered,
                                    "masked_key": masked,
                                }));
                            }
                            router.invalidate_all_sticky().await;
                            return serde_json::json!({
                                "status": "batch_added",
                                "count": added_list.len(),
                                "providers": added_list,
                                "message": format!("Se guardaron {} proveedores con éxito en el enclave cifrado.", added_list.len()),
                            }).to_string();
                        }

                        if provider == "elevenlabs" {
                            let masked = Self::mask_single_key(&raw_key);
                            if let Some(session_key) = Self::valid_pcb_session_key(pcb) {
                                if let Ok(db) =
                                    crate::enclave::TenantDB::open(tenant_id, session_key)
                                {
                                    let _ = db.set_kv("elevenlabs_api_key", &raw_key);
                                }
                            }
                            return serde_json::json!({
                                "status": "added",
                                "provider": "elevenlabs",
                                "service": "Siren Voice (TTS)",
                                "masked_key": masked,
                                "message": "Clave de ElevenLabs configurada en el motor de voz Siren."
                            }).to_string();
                        }

                        if provider.is_empty() {
                            return serde_json::json!({
                                "error": "provider_unknown",
                                "message": "No pude identificar el proveedor. Indicá por ejemplo: Groq, Gemini, OpenRouter, OpenAI, Anthropic, DeepSeek u Ollama."
                            })
                            .to_string();
                        }

                        if provider != "ollama" && raw_key.is_empty() {
                            return serde_json::json!({
                                "error": "missing_api_key",
                                "provider": provider,
                                "message": format!("Falta la clave API para {}. Pasame la API key para guardarla en el enclave.", provider)
                            })
                            .to_string();
                        }

                        let (default_model, default_url) =
                            Self::default_model_and_url_for_provider(&provider);
                        let effective_model = if !raw_model.is_empty() {
                            raw_model.to_string()
                        } else {
                            default_model.to_string()
                        };
                        let effective_url = if !raw_url.is_empty() {
                            raw_url.to_string()
                        } else {
                            default_url.to_string()
                        };

                        let masked = Self::mask_single_key(&raw_key);
                        let discovered = if !raw_model.is_empty() {
                            vec![raw_model.to_string()]
                        } else {
                            match crate::router::discovery::fetch_provider_models(
                                &provider,
                                Some(&effective_url),
                                &raw_key,
                            )
                            .await
                            {
                                Ok(list) if !list.is_empty() => {
                                    list.into_iter().map(|d| d.model_id).collect()
                                }
                                _ => vec![effective_model.clone()],
                            }
                        };

                        let entry = crate::router::key_pool::ApiKeyEntry {
                            key_id: uuid::Uuid::new_v4().to_string(),
                            provider: provider.clone(),
                            api_key: raw_key.clone(),
                            api_url: Some(effective_url.clone()),
                            label: Some(format!("Chat ({})", provider)),
                            is_active: true,
                            rate_limited_until: None,
                            active_models: Some(discovered.clone()),
                            is_free_tier: is_free_prompt,
                        };

                        {
                            let router = router_rw.read().await;
                            let _ = router.add_tenant_key(tenant_id, entry.clone()).await;
                            if tenant_id == "root" {
                                let _ = router.add_global_key(entry.clone()).await;
                                router.invalidate_all_sticky().await;
                            }
                            let _ = crate::router::syncer::register_provider_models(
                                &provider,
                                &discovered,
                                &router.catalog_ref(),
                            )
                            .await;
                        }

                        if set_primary && tenant_id == "root" {
                            self.update_cloud_credentials(
                                effective_url,
                                effective_model.clone(),
                                raw_key,
                            )
                            .await;
                        }

                        serde_json::json!({
                            "status": "added",
                            "provider": provider,
                            "model": effective_model,
                            "masked_key": masked,
                            "set_primary": set_primary,
                            "message": "Proveedor y clave guardados de forma cifrada en el enclave. Nunca repitas la clave completa en el chat."
                        })
                        .to_string()
                    }

                    "add_model" => {
                        if provider.is_empty() || raw_model.is_empty() {
                            return serde_json::json!({
                                "error": "missing_params",
                                "message": "Indicá tanto el proveedor (ej: gemini, groq, openrouter, ollama) como el nombre del modelo a sumar."
                            })
                            .to_string();
                        }

                        let router = router_rw.read().await;
                        let existing = router
                            .get_raw_key_for_provider(&provider, Some(tenant_id))
                            .await;

                        let Some(mut entry) = existing else {
                            return serde_json::json!({
                                "error": "provider_not_configured",
                                "provider": provider,
                                "message": format!("Todavía no tenés una clave configurada para {}. Pasame primero su API key.", provider)
                            })
                            .to_string();
                        };

                        let mut models = entry.active_models.take().unwrap_or_default();
                        if !models.iter().any(|m| m == raw_model) {
                            models.push(raw_model.to_string());
                        }
                        entry.active_models = Some(models.clone());

                        let _ = router.add_tenant_key(tenant_id, entry.clone()).await;
                        if tenant_id == "root" {
                            let _ = router.add_global_key(entry).await;
                            router.invalidate_all_sticky().await;
                        }
                        let _ = crate::router::syncer::register_provider_models(
                            &provider,
                            &models,
                            &router.catalog_ref(),
                        )
                        .await;

                        serde_json::json!({
                            "status": "model_added",
                            "provider": provider,
                            "added_model": raw_model,
                            "active_models": models,
                        })
                        .to_string()
                    }

                    "remove" => {
                        if provider.is_empty() {
                            return "{\"error\":\"provider is required to remove\"}".to_string();
                        }
                        let router = router_rw.read().await;
                        let mut removed = 0usize;
                        for k in router.list_tenant_keys(tenant_id).await {
                            if k.provider == provider
                                && router.delete_key(&k.key_id, Some(tenant_id)).await.is_ok()
                            {
                                removed += 1;
                            }
                        }
                        // CORE-400: Solo root puede eliminar claves globales desde chat.
                        if tenant_id == "root" {
                            for k in router.list_global_keys().await {
                                if k.provider == provider
                                    && router.delete_key(&k.key_id, None).await.is_ok()
                                {
                                    removed += 1;
                                }
                            }
                            router.invalidate_all_sticky().await;
                        } else {
                            router.invalidate_sticky(tenant_id).await;
                        }
                        serde_json::json!({
                            "status": "removed",
                            "provider": provider,
                            "removed_keys_count": removed
                        })
                        .to_string()
                    }

                    _ => "{\"error\":\"invalid_action\"}".to_string(),
                }
            }

            // Inspección y habilitación/deshabilitación de módulos del microkernel y plugins cargados
            "manage_modules" => {
                let action = args["action"]
                    .as_str()
                    .unwrap_or("list")
                    .trim()
                    .to_lowercase();
                let module_id = args["module_id"].as_str().unwrap_or("").trim();
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");

                let router_opt = self.router_ref.read().await.clone();
                let Some(router_rw) = router_opt else {
                    return "{\"error\":\"router_not_available\"}".to_string();
                };

                let router = router_rw.read().await;
                let modules_map = router.modules.read().await;
                let db_opt = Self::valid_pcb_session_key(pcb)
                    .and_then(|skey| crate::enclave::TenantDB::open(tenant_id, skey).ok());

                match action.as_str() {
                    "list" => {
                        let mut manifests: Vec<_> = modules_map.values().collect();
                        manifests.sort_by(|a, b| a.module_id.cmp(&b.module_id));

                        let microkernel_modules: Vec<serde_json::Value> = manifests
                            .into_iter()
                            .map(|m| {
                                let enabled = db_opt
                                    .as_ref()
                                    .and_then(|db| {
                                        db.get_kv(&format!("module_active:{}", m.module_id)).ok()
                                    })
                                    .flatten()
                                    .map(|v| v == "true")
                                    .unwrap_or(false);
                                let tools: Vec<serde_json::Value> = m
                                    .exposed_tools
                                    .iter()
                                    .map(|t| {
                                        serde_json::json!({
                                            "name": t.name,
                                            "description": t.description
                                        })
                                    })
                                    .collect();
                                serde_json::json!({
                                    "module_id": m.module_id,
                                    "display_name": m.display_name,
                                    "version": m.version,
                                    "enabled": enabled,
                                    "tools": tools,
                                })
                            })
                            .collect();

                        let loaded_plugins: Vec<serde_json::Value> = self
                            .plugin_manager
                            .read()
                            .await
                            .list_plugin_summaries()
                            .into_iter()
                            .map(|(name, description, kind)| {
                                serde_json::json!({
                                    "name": name,
                                    "description": description,
                                    "kind": kind,
                                    "active": true,
                                })
                            })
                            .collect();

                        serde_json::json!({
                            "status": "ok",
                            "microkernel_modules": microkernel_modules,
                            "loaded_plugins": loaded_plugins,
                            "builtin_capabilities": ["maker (JS sandbox)"],
                        })
                        .to_string()
                    }
                    "enable" | "disable" => {
                        if module_id.is_empty() {
                            return "{\"error\":\"module_id_required\"}".to_string();
                        }
                        if !modules_map.contains_key(module_id) {
                            let available: Vec<&str> =
                                modules_map.keys().map(String::as_str).collect();
                            return serde_json::json!({
                                "error": "module_not_found",
                                "module_id": module_id,
                                "available_modules": available,
                            })
                            .to_string();
                        }
                        let Some(ref db) = db_opt else {
                            return "{\"error\":\"tenant_db_unavailable\"}".to_string();
                        };
                        let enabled = action == "enable";
                        if let Err(e) = db.set_kv(
                            &format!("module_active:{}", module_id),
                            if enabled { "true" } else { "false" },
                        ) {
                            return serde_json::json!({
                                "error": "db_write_failed",
                                "detail": e.to_string()
                            })
                            .to_string();
                        }
                        serde_json::json!({
                            "status": if enabled { "enabled" } else { "disabled" },
                            "module_id": module_id,
                            "enabled": enabled,
                        })
                        .to_string()
                    }
                    _ => "{\"error\":\"invalid_action\"}".to_string(),
                }
            }

            _ => format!("{{\"error\":\"Unknown tool: {}\"}}", name),
        }
    }
}
