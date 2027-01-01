use crate::agents::node::AgentRole;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

/// Nombres de archivo para cada rol (sin extensión).
const CHAT_AGENT_FILE: &str = "chat_agent";
const PROJECT_SUPERVISOR_FILE: &str = "project_supervisor";
const SUPERVISOR_FILE: &str = "supervisor";
const SPECIALIST_FILE: &str = "specialist";

/// Carga las instrucciones de rol desde `kernel/config/agents/*.md` en runtime (CORE-197).
/// Los archivos son editables sin recompilar (ADR-CAA-004).
/// Si un archivo no está disponible, usa un fallback embebido.
pub struct InstructionLoader {
    /// Directorio base donde viven los archivos .md
    config_dir: PathBuf,
    /// Cache en memoria: filename_stem → contenido
    cache: HashMap<String, String>,
}

impl InstructionLoader {
    pub fn new(config_dir: impl Into<PathBuf>) -> Self {
        Self {
            config_dir: config_dir.into(),
            cache: HashMap::new(),
        }
    }

    /// Crea un loader con la ruta estándar relativa al workspace de Aegis.
    /// Respeta `AEGIS_AGENTS_CONFIG_DIR` si está seteada, permitiendo override
    /// en deployments donde el binario no vive junto al repositorio.
    pub fn default_from_workspace(workspace_root: &Path) -> Self {
        if let Ok(dir) = std::env::var("AEGIS_AGENTS_CONFIG_DIR") {
            return Self::new(dir);
        }
        Self::new(workspace_root.join("kernel").join("config").join("agents"))
    }

    /// Precarga todos los archivos de instrucciones al inicializar.
    ///
    /// Semántica de logging:
    /// - Si el directorio de config no existe → DEBUG (operación normal en producción;
    ///   los fallbacks embebidos via include_str! son suficientes).
    /// - Si el directorio existe pero falta un archivo → WARN (instalación incompleta).
    /// - Si un archivo carga correctamente → INFO.
    pub fn preload(&mut self) -> anyhow::Result<()> {
        // Si el directorio de config no existe en absoluto, no hay nada que cargar.
        // Esto es normal en deployments donde solo se usa el fallback embebido.
        if !self.config_dir.exists() {
            tracing::debug!(
                "[InstructionLoader] Config dir not found at {:?} — using compiled-in fallbacks.",
                self.config_dir
            );
            let files = [
                CHAT_AGENT_FILE,
                PROJECT_SUPERVISOR_FILE,
                SUPERVISOR_FILE,
                SPECIALIST_FILE,
            ];
            for name in &files {
                self.cache
                    .insert(name.to_string(), Self::fallback(name).to_string());
            }
            return Ok(());
        }

        let files = [
            CHAT_AGENT_FILE,
            PROJECT_SUPERVISOR_FILE,
            SUPERVISOR_FILE,
            SPECIALIST_FILE,
        ];
        for name in &files {
            let path = self.config_dir.join(format!("{}.md", name));
            match std::fs::read_to_string(&path) {
                Ok(content) => {
                    info!(
                        "[InstructionLoader] Loaded {}.md ({} chars)",
                        name,
                        content.len()
                    );
                    self.cache.insert(name.to_string(), content);
                }
                Err(e) => {
                    // Directory exists but a specific file is missing — that IS unexpected.
                    warn!(
                        "[InstructionLoader] Could not load {}.md: {}. Using fallback.",
                        name, e
                    );
                    self.cache
                        .insert(name.to_string(), Self::fallback(name).to_string());
                }
            }
        }
        Ok(())
    }

    /// Retorna las instrucciones para un rol dado.
    /// Si el archivo no está en cache, intenta leerlo del disco.
    /// Si falla, retorna el fallback embebido.
    pub fn instructions_for(&mut self, role: &AgentRole) -> String {
        let key = Self::key_for_role(role);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        // Intentar leer del disco (por si fue editado en runtime)
        let path = self.config_dir.join(format!("{}.md", key));
        match std::fs::read_to_string(&path) {
            Ok(content) => {
                self.cache.insert(key.clone(), content.clone());
                content
            }
            Err(_) => {
                let fb = Self::fallback(&key).to_string();
                self.cache.insert(key, fb.clone());
                fb
            }
        }
    }

    /// Construye el system prompt para un nodo: instrucciones de rol + contexto de proyecto.
    pub fn build_system_prompt(
        &mut self,
        role: &AgentRole,
        project_id: &str,
        extra_context: Option<&str>,
    ) -> String {
        let instructions = self.instructions_for(role);
        let mut prompt = format!("# Proyecto: {}\n\n{}\n", project_id, instructions);
        if let Some(ctx) = extra_context {
            prompt.push_str("\n---\n\n## Contexto previo\n\n");
            prompt.push_str(ctx);
            prompt.push('\n');
        }
        prompt
    }

    fn key_for_role(role: &AgentRole) -> String {
        match role {
            AgentRole::ChatAgent => CHAT_AGENT_FILE.to_string(),
            AgentRole::ProjectSupervisor { .. } => PROJECT_SUPERVISOR_FILE.to_string(),
            AgentRole::Supervisor { .. } => SUPERVISOR_FILE.to_string(),
            AgentRole::Specialist { .. } => SPECIALIST_FILE.to_string(),
        }
    }

    /// Instrucciones de fallback embebidas en el binario (include_str! en build-time).
    /// Garantizan que el servidor funcione correctamente aunque los .md no estén
    /// en el filesystem del deployment. El texto completo es idéntico al de los
    /// archivos editables en kernel/config/agents/.
    fn fallback(key: &str) -> &'static str {
        match key {
            CHAT_AGENT_FILE => {
                include_str!("../../../../config/agents/chat_agent.md")
            }
            PROJECT_SUPERVISOR_FILE => {
                include_str!("../../../../config/agents/project_supervisor.md")
            }
            SUPERVISOR_FILE => {
                include_str!("../../../../config/agents/supervisor.md")
            }
            SPECIALIST_FILE => {
                include_str!("../../../../config/agents/specialist.md")
            }
            _ => "Agente de Aegis OS. Ejecutá tu tarea y reportá el resultado.",
        }
    }
}

/// Template para el state summary generado por supervisores al cerrar sesión (CORE-207).
pub fn state_summary_template(fecha: &str) -> String {
    format!(
        "## Estado al {fecha}\n\n\
         ### Completado\n\
         \n\
         ### En progreso\n\
         \n\
         ### Decisiones tomadas\n\
         \n\
         ### Pendiente\n\
         \n\
         ### Sub-supervisores y specialists activos\n\
         \n\
         ### Contexto importante\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn test_fallback_for_all_roles() {
        let roles = [
            AgentRole::ChatAgent,
            AgentRole::ProjectSupervisor {
                name: "p".into(),
                description: "d".into(),
            },
            AgentRole::Supervisor {
                name: "s".into(),
                scope: "sc".into(),
            },
            AgentRole::Specialist { scope: "sp".into() },
        ];
        let mut loader = InstructionLoader::new("/nonexistent/path");
        for role in &roles {
            let instructions = loader.instructions_for(role);
            assert!(!instructions.is_empty());
        }
    }

    #[test]
    fn test_load_from_disk() {
        let dir = tempdir().unwrap();
        let content = "# Test Supervisor\nEjecutá tu tarea.";
        let path = dir.path().join("supervisor.md");
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(content.as_bytes()).unwrap();

        let mut loader = InstructionLoader::new(dir.path());
        let role = AgentRole::Supervisor {
            name: "Test".into(),
            scope: "test scope".into(),
        };
        let instructions = loader.instructions_for(&role);
        assert_eq!(instructions.trim(), content.trim());
    }

    #[test]
    fn test_build_system_prompt_includes_project() {
        let mut loader = InstructionLoader::new("/nonexistent");
        let role = AgentRole::Specialist {
            scope: "leer mod.rs".into(),
        };
        let prompt = loader.build_system_prompt(&role, "aegis-os", None);
        assert!(prompt.contains("aegis-os"));
    }

    #[test]
    fn test_state_summary_template_contains_sections() {
        let template = state_summary_template("2026-04-26");
        assert!(template.contains("Completado"));
        assert!(template.contains("En progreso"));
        assert!(template.contains("Decisiones tomadas"));
        assert!(template.contains("Pendiente"));
        assert!(template.contains("Contexto importante"));
        assert!(template.contains("2026-04-26"));
    }

    #[test]
    fn test_readonly_skill_index_and_traversal_guard() {
        let dir = tempdir().unwrap();
        let skill_dir = dir.path().join("release_notes");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: release_notes\ndescription: Draft concise release notes\n---\n# Body\nFollow changelog format.",
        )
        .unwrap();

        let index = load_readonly_skill_index(dir.path());
        assert_eq!(index.len(), 1);
        assert_eq!(index[0].name, "release_notes");
        assert_eq!(index[0].description, "Draft concise release notes");

        let body = read_skill_body(dir.path(), "release_notes").unwrap();
        assert!(body.contains("Follow changelog format."));
        assert!(read_skill_body(dir.path(), "../secret").is_none());
        assert!(read_skill_body(dir.path(), "a/b").is_none());
    }
}

/// Summary metadata for a declarative read-only Markdown skill (`SKILL.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSummary {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

fn parse_skill_frontmatter(raw: &str) -> (Option<String>, Option<String>, &str) {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some(end_idx) = rest.find("\n---") {
            let fm = &rest[..end_idx];
            let body = rest[end_idx + 4..].trim_start();
            let mut name = None;
            let mut desc = None;
            for line in fm.lines() {
                if let Some(v) = line.strip_prefix("name:") {
                    name = Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
                } else if let Some(v) = line.strip_prefix("description:") {
                    desc = Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
                }
            }
            return (name, desc, body);
        }
    }
    (None, None, raw)
}

/// Scans `<skills_dir>/<skill_name>/SKILL.md` in read-only mode and returns a
/// compact index suitable for injection without loading full skill bodies.
pub fn load_readonly_skill_index(skills_dir: &Path) -> Vec<SkillSummary> {
    let Ok(entries) = std::fs::read_dir(skills_dir) else {
        return Vec::new();
    };
    let mut skills = Vec::new();
    for entry in entries.flatten() {
        let dir_path = entry.path();
        if !dir_path.is_dir() {
            continue;
        }
        let skill_file = dir_path.join("SKILL.md");
        if !skill_file.is_file() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&skill_file) else {
            continue;
        };
        let (fm_name, fm_desc, _) = parse_skill_frontmatter(&content);
        let fallback_name = entry.file_name().to_string_lossy().into_owned();
        skills.push(SkillSummary {
            name: fm_name.filter(|s| !s.is_empty()).unwrap_or(fallback_name),
            description: fm_desc.unwrap_or_default(),
            path: skill_file,
        });
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// Reads a single read-only skill body by safe folder name, rejecting path
/// traversal attempts and symlink escapes outside `skills_dir`.
pub fn read_skill_body(skills_dir: &Path, name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return None;
    }
    let base_canon = std::fs::canonicalize(skills_dir).ok()?;
    let target_canon = std::fs::canonicalize(skills_dir.join(trimmed).join("SKILL.md")).ok()?;
    if !target_canon.starts_with(&base_canon) {
        return None;
    }
    let content = std::fs::read_to_string(target_canon).ok()?;
    let (_, _, body) = parse_skill_frontmatter(&content);
    Some(body.to_string())
}
