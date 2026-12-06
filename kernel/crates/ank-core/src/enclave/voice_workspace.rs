use super::TenantDB;
use anyhow::Result;

const PERSONA_KEY: &str = "agent_persona";
const PERSONA_MAX_LEN: usize = 4000;
const ONBOARDING_STEP_KEY: &str = "onboarding_step";
const ONBOARDING_NAME_KEY: &str = "onboarding_pending_name";

impl TenantDB {
    pub fn set_persona(&self, persona: &str) -> Result<()> {
        anyhow::ensure!(
            persona.len() <= PERSONA_MAX_LEN,
            "Persona exceeds maximum length of {} characters",
            PERSONA_MAX_LEN
        );
        self.set_kv(PERSONA_KEY, persona)
    }

    pub fn get_persona(&self) -> Result<Option<String>> {
        self.get_kv(PERSONA_KEY)
    }

    pub fn delete_persona(&self) -> Result<()> {
        use anyhow::Context;
        self.connection
            .execute("DELETE FROM kv_store WHERE key = ?1", [PERSONA_KEY])
            .context("Failed to delete agent persona")?;
        Ok(())
    }

    /// Retorna el step actual del onboarding:
    /// None = no iniciado, Some("name") = esperando nombre, Some("style") = esperando estilo
    pub fn get_onboarding_step(&self) -> Result<Option<String>> {
        self.get_kv(ONBOARDING_STEP_KEY)
    }

    pub fn set_onboarding_step(&self, step: &str) -> Result<()> {
        self.set_kv(ONBOARDING_STEP_KEY, step)
    }

    pub fn clear_onboarding(&self) -> Result<()> {
        self.connection.execute(
            "DELETE FROM kv_store WHERE key IN (?1, ?2)",
            [ONBOARDING_STEP_KEY, ONBOARDING_NAME_KEY],
        )?;
        Ok(())
    }

    pub fn set_onboarding_name(&self, name: &str) -> Result<()> {
        self.set_kv(ONBOARDING_NAME_KEY, name)
    }

    pub fn get_onboarding_name(&self) -> Result<Option<String>> {
        self.get_kv(ONBOARDING_NAME_KEY)
    }

    // ── EPIC 63 (CORE-412): Multi-Speaker Enrolled Voices & Biometrics Gate ──

    pub fn list_enrolled_voices(&self) -> Result<Vec<crate::speaker_id::EnrolledSpeakerProfile>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, label, fingerprint_json, threshold, sample_count, COALESCE(created_at, '')
             FROM enrolled_voices
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let id: String = row.get(0)?;
                let label: String = row.get(1)?;
                let fp_json: String = row.get(2)?;
                let threshold: f32 = row.get::<_, f64>(3)? as f32;
                let sample_count: usize = row.get::<_, i64>(4)?.max(1) as usize;
                let created_at: String = row.get(5)?;
                Ok((id, label, fp_json, threshold, sample_count, created_at))
            })?
            .filter_map(|r| r.ok())
            .filter_map(
                |(id, label, fp_json, threshold, sample_count, created_at)| {
                    let fingerprint: Vec<f32> = serde_json::from_str(&fp_json).ok()?;
                    Some(crate::speaker_id::EnrolledSpeakerProfile {
                        id,
                        label,
                        fingerprint,
                        threshold,
                        sample_count,
                        created_at,
                    })
                },
            )
            .collect();
        Ok(rows)
    }

    pub fn upsert_enrolled_voice(
        &self,
        profile: &crate::speaker_id::EnrolledSpeakerProfile,
    ) -> Result<()> {
        use anyhow::Context;
        let fp_json = serde_json::to_string(&profile.fingerprint)?;
        self.connection
            .execute(
                "INSERT OR REPLACE INTO enrolled_voices (id, label, fingerprint_json, threshold, sample_count, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)",
                rusqlite::params![
                    profile.id,
                    profile.label,
                    fp_json,
                    f64::from(profile.threshold),
                    profile.sample_count as i64
                ],
            )
            .context("Failed to upsert enrolled voice")?;
        Ok(())
    }

    pub fn delete_enrolled_voice(&self, id: &str) -> Result<bool> {
        let n = self
            .connection
            .execute("DELETE FROM enrolled_voices WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    pub fn get_voice_gate_enabled(&self) -> Result<bool> {
        match self.get_kv("voice_biometrics_gate")? {
            Some(v) => Ok(v != "false" && v != "0"),
            None => Ok(true),
        }
    }

    pub fn set_voice_gate_enabled(&self, enabled: bool) -> Result<()> {
        self.set_kv(
            "voice_biometrics_gate",
            if enabled { "true" } else { "false" },
        )
    }

    pub fn get_voice_wake_phrase(&self) -> Result<Option<String>> {
        Ok(self
            .get_kv("voice_wake_phrase")?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    }

    pub fn set_voice_wake_phrase(&self, phrase: &str) -> Result<()> {
        self.set_kv("voice_wake_phrase", phrase.trim())
    }

    pub fn get_voice_always_on_enabled(&self) -> Result<bool> {
        match self.get_kv("voice_always_on_enabled")? {
            Some(v) => Ok(v != "false" && v != "0"),
            None => Ok(true),
        }
    }

    pub fn set_voice_always_on_enabled(&self, enabled: bool) -> Result<()> {
        self.set_kv(
            "voice_always_on_enabled",
            if enabled { "true" } else { "false" },
        )
    }
}

// --- CORE-276: Approved external paths ---
const APPROVED_PATHS_KEY: &str = "approved_paths";
const AUTONOMOUS_PROJECTS_KEY: &str = "autonomous_projects";

impl TenantDB {
    /// Returns the list of external paths approved by the user for specialist access.
    pub fn get_approved_paths(&self) -> Result<Vec<String>> {
        match self.get_kv(APPROVED_PATHS_KEY)? {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(vec![]),
        }
    }

    /// Adds a path to the approved list. Idempotent.
    pub fn add_approved_path(&self, path: &str) -> Result<()> {
        let mut paths = self.get_approved_paths().unwrap_or_default();
        if !paths.iter().any(|p| p == path) {
            paths.push(path.to_string());
        }
        let json = serde_json::to_string(&paths)
            .map_err(|e| anyhow::anyhow!("Failed to serialize approved_paths: {}", e))?;
        self.set_kv(APPROVED_PATHS_KEY, &json)
    }

    /// Revokes approval for a path.
    pub fn remove_approved_path(&self, path: &str) -> Result<()> {
        let paths: Vec<String> = self
            .get_approved_paths()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p != path)
            .collect();
        let json = serde_json::to_string(&paths)
            .map_err(|e| anyhow::anyhow!("Failed to serialize approved_paths: {}", e))?;
        self.set_kv(APPROVED_PATHS_KEY, &json)
    }

    // --- Per-project autonomous mode (skip path-approval gate) ---

    /// Project IDs the user marked as "autonomous". Specialists working in these
    /// projects skip the external-path approval gate — full filesystem access,
    /// no per-path prompts. Opt-in, per project.
    pub fn get_autonomous_projects(&self) -> Result<Vec<String>> {
        match self.get_kv(AUTONOMOUS_PROJECTS_KEY)? {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(vec![]),
        }
    }

    /// Whether a specific project is in autonomous mode.
    pub fn is_project_autonomous(&self, project_id: &str) -> bool {
        self.get_autonomous_projects()
            .map(|ps| ps.iter().any(|p| p == project_id))
            .unwrap_or(false)
    }

    /// Enable or disable autonomous mode for a project. Idempotent.
    pub fn set_project_autonomous(&self, project_id: &str, enabled: bool) -> Result<()> {
        let mut projects = self.get_autonomous_projects().unwrap_or_default();
        let present = projects.iter().any(|p| p == project_id);
        if enabled && !present {
            projects.push(project_id.to_string());
        } else if !enabled && present {
            projects.retain(|p| p != project_id);
        }
        let json = serde_json::to_string(&projects)
            .map_err(|e| anyhow::anyhow!("Failed to serialize autonomous_projects: {}", e))?;
        self.set_kv(AUTONOMOUS_PROJECTS_KEY, &json)
    }
}
