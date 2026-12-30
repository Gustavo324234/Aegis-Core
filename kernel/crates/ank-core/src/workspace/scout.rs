use crate::agents::project_ledger::{BacklogPriority, ProjectLedger};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    ".next",
    ".expo",
    "__pycache__",
    ".venv",
    "venv",
    "vendor",
];

const SOURCE_EXTS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "py", "go", "java", "kt", "swift", "c", "cpp", "h",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHotspot {
    pub path: String,
    pub lines: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoHit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoutOption {
    pub id: String,
    pub title: String,
    pub category: String,
    pub rationale: String,
    pub impact: String,
    pub effort: String,
    pub execution_prompt: String,
    pub done_check: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowupSuggestion {
    pub label: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectScoutReport {
    pub project_root: String,
    pub repo_name: String,
    pub github_repo: Option<String>,
    pub ecosystems: Vec<String>,
    pub current_branch: Option<String>,
    pub dirty_files: usize,
    pub recent_commits: Vec<String>,
    pub has_architecture_map: bool,
    pub has_roadmap: bool,
    pub has_ci_workflows: bool,
    pub source_file_count: usize,
    pub test_file_count: usize,
    pub largest_files: Vec<FileHotspot>,
    pub todos: Vec<TodoHit>,
    pub options: Vec<ScoutOption>,
    pub followups: Vec<FollowupSuggestion>,
}

pub struct ProjectScout;

impl ProjectScout {
    /// Performs a fast deterministic scan (< 2s) of a local repository and
    /// synthesizes 3-4 actionable engineering proposals plus follow-up chips.
    pub fn scan(project_root: &Path, ledger: Option<&ProjectLedger>) -> ProjectScoutReport {
        let repo_name = project_root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("project")
            .to_string();
        let github_repo =
            crate::workspace::config::detect_github_repo_from_git_config(project_root);

        let mut ecosystems = Vec::new();
        if project_root.join("Cargo.toml").is_file()
            || project_root.join("kernel/Cargo.toml").is_file()
        {
            ecosystems.push("rust".to_string());
        }
        if project_root.join("package.json").is_file()
            || project_root.join("shell/ui/package.json").is_file()
        {
            ecosystems.push("typescript".to_string());
        }
        if project_root.join("pyproject.toml").is_file()
            || project_root.join("requirements.txt").is_file()
        {
            ecosystems.push("python".to_string());
        }
        if project_root.join("go.mod").is_file() {
            ecosystems.push("go".to_string());
        }

        let has_architecture_map = project_root.join("docs/ARCHITECTURE_MAP.md").is_file();
        let has_roadmap = project_root.join("ROADMAP.md").is_file();
        let has_ci_workflows = project_root.join(".github/workflows").is_dir();

        let mut source_file_count = 0usize;
        let mut test_file_count = 0usize;
        let mut file_sizes: Vec<FileHotspot> = Vec::new();
        let mut todos: Vec<TodoHit> = Vec::new();
        let mut rust_files_without_tests: Vec<String> = Vec::new();

        walk_repo(
            project_root,
            project_root,
            0,
            6,
            &mut source_file_count,
            &mut test_file_count,
            &mut file_sizes,
            &mut todos,
            &mut rust_files_without_tests,
        );

        file_sizes.sort_by_key(|a| std::cmp::Reverse(a.lines));
        let largest_files: Vec<FileHotspot> = file_sizes.into_iter().take(5).collect();
        todos.truncate(10);

        let current_branch = git_output_sync(project_root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let dirty_files = git_output_sync(project_root, &["status", "--short"])
            .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0);
        let recent_commits = git_output_sync(project_root, &["log", "-n", "5", "--oneline"])
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();

        let options = build_options(
            &repo_name,
            &ecosystems,
            has_architecture_map,
            has_ci_workflows,
            &largest_files,
            &todos,
            &rust_files_without_tests,
            ledger,
        );

        let followups = vec![
            FollowupSuggestion {
                label: "Auditar tests faltantes".to_string(),
                prompt: "Analizá qué módulos críticos del proyecto no tienen tests unitarios y proponé un plan corto.".to_string(),
            },
            FollowupSuggestion {
                label: "Configurar turno nocturno".to_string(),
                prompt: "Configurá el turno nocturno de Aegis para este proyecto de 01:00 a 07:00 con máximo 3 misiones.".to_string(),
            },
            FollowupSuggestion {
                label: "Ver backlog y Playbook".to_string(),
                prompt: "Mostrame el backlog pendiente y las reglas aprendidas en el Playbook de este proyecto.".to_string(),
            },
        ];

        ProjectScoutReport {
            project_root: project_root.to_string_lossy().to_string(),
            repo_name,
            github_repo,
            ecosystems,
            current_branch,
            dirty_files,
            recent_commits,
            has_architecture_map,
            has_roadmap,
            has_ci_workflows,
            source_file_count,
            test_file_count,
            largest_files,
            todos,
            options,
            followups,
        }
    }

    pub fn extract_local_dir_from_prompt(prompt: &str) -> Option<std::path::PathBuf> {
        let stripped = strip_leading_context_prefix(prompt);
        for raw_tok in stripped.split_whitespace() {
            let trimmed = raw_tok
                .trim_matches(['`', '"', '\'', '(', ')', '[', ']', '<', '>'])
                .trim_end_matches(['.', ',', ';', ':', '!', '?']);
            if trimmed.len() < 3 {
                continue;
            }
            let bytes = trimmed.as_bytes();
            let is_windows_drive = bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && (bytes[2] == b'\\' || bytes[2] == b'/');
            let is_unix_abs = bytes[0] == b'/' && trimmed.matches('/').count() >= 2;
            if !is_windows_drive && !is_unix_abs {
                continue;
            }
            let candidate = Path::new(trimmed);
            if candidate.is_dir() {
                let resolved = candidate
                    .canonicalize()
                    .map(|p| {
                        let s = p.to_string_lossy();
                        if let Some(clean) = s.strip_prefix(r"\\?\") {
                            std::path::PathBuf::from(clean)
                        } else {
                            p
                        }
                    })
                    .unwrap_or_else(|_| candidate.to_path_buf());
                return Some(resolved);
            }
        }
        None
    }

    pub fn is_proactive_discovery_prompt(prompt: &str, has_local_dir_in_prompt: bool) -> bool {
        let stripped = strip_leading_context_prefix(prompt);
        let lower = stripped.to_lowercase();
        let mutation_orders = [
            "agregá un test",
            "agrega un test",
            "añadí un test",
            "anadi un test",
            "creá una rama",
            "crea una rama",
            "abrí el pr",
            "abri el pr",
            "abrir el pr",
            "mergealo",
            "mergeá",
            "corré cargo",
            "corre cargo",
            "ejecutá cargo",
            "ejecuta cargo",
            "modificá el archivo",
            "modifica el archivo",
            "arreglá el bug",
            "arregla el bug",
        ];
        if mutation_orders.iter().any(|k| lower.contains(k)) {
            return false;
        }
        let direct_discovery = [
            "qué podemos mejorar",
            "que podemos mejorar",
            "qué se puede mejorar",
            "que se puede mejorar",
            "qué mejorarías",
            "que mejorarias",
            "qué opciones",
            "que opciones",
            "qué hacemos con",
            "que hacemos con",
            "qué hacemos en",
            "que hacemos en",
            "oportunidades de mejora",
            "puntos débiles",
            "puntos debiles",
            "puntos fuertes y",
            "analizá el proyecto",
            "analiza el proyecto",
            "auditá el proyecto",
            "audita el proyecto",
            "revisá el proyecto",
            "revisa el proyecto",
            "escaneá el proyecto",
            "escanea el proyecto",
        ];
        if direct_discovery.iter().any(|k| lower.contains(k)) {
            return true;
        }
        let mentions_project = has_local_dir_in_prompt
            || ["proyecto", "repositorio", "repo", "workspace", "carpeta"]
                .iter()
                .any(|k| lower.contains(k));
        let discovery_verbs = [
            "mejorar", "mejoras", "opciones", "auditar", "auditá", "audita", "backlog", "veamos",
        ];
        mentions_project && discovery_verbs.iter().any(|k| lower.contains(k))
    }

    pub fn format_summary_markdown(report: &ProjectScoutReport) -> String {
        let mut out = format!(
            "### Diagnóstico de `{}`\n- **Stack:** {}\n- **Rama actual:** `{}` ({} archivo(s) modificados)\n- **Archivos fuente:** {} · **Archivos de test:** {}\n- **Mapa de arquitectura:** {} · **CI Workflows:** {}",
            report.repo_name,
            if report.ecosystems.is_empty() {
                "no detectado".to_string()
            } else {
                report.ecosystems.join(", ")
            },
            report.current_branch.as_deref().unwrap_or("—"),
            report.dirty_files,
            report.source_file_count,
            report.test_file_count,
            if report.has_architecture_map { "✅" } else { "⚠️ falta" },
            if report.has_ci_workflows { "✅" } else { "⚠️ falta" },
        );

        if let Some(top) = report.largest_files.first() {
            out.push_str(&format!(
                "\n- **Archivo más grande:** `{}` ({} líneas)",
                top.path, top.lines
            ));
        }
        if !report.todos.is_empty() {
            out.push_str(&format!(
                "\n- **TODO/FIXME detectados:** {} (ej. `{}:{}`)",
                report.todos.len(),
                report.todos[0].path,
                report.todos[0].line
            ));
        }
        out
    }

    pub fn encode_options_marker(report: &ProjectScoutReport) -> String {
        use base64::Engine as _;
        let payload = serde_json::json!({
            "repo_name": report.repo_name,
            "options": report.options,
        });
        let b64 = base64::engine::general_purpose::STANDARD.encode(payload.to_string().as_bytes());
        format!("[AEGIS_PROJECT_OPTIONS:{b64}]")
    }

    pub fn encode_followups_marker(followups: &[FollowupSuggestion]) -> String {
        use base64::Engine as _;
        let json_str = serde_json::to_string(followups).unwrap_or_else(|_| "[]".to_string());
        let b64 = base64::engine::general_purpose::STANDARD.encode(json_str.as_bytes());
        format!("[AEGIS_FOLLOWUPS:{b64}]")
    }
}

fn should_skip_dir(name: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    if name.starts_with('.') && name != ".github" {
        return true;
    }
    if SKIP_DIRS.contains(&name) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.contains("venv")
        || lower.contains("site-packages")
        || lower.contains("node_modules")
        || lower.contains("server_data")
        || lower.contains("dev_data")
        || lower == "target"
        || lower == "__pycache__"
}

#[allow(clippy::too_many_arguments)]
fn walk_repo(
    root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    source_file_count: &mut usize,
    test_file_count: &mut usize,
    file_sizes: &mut Vec<FileHotspot>,
    todos: &mut Vec<TodoHit>,
    rust_files_without_tests: &mut Vec<String>,
) {
    if depth > max_depth || *source_file_count > 1200 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if SKIP_DIRS.contains(&name) {
            continue;
        }
        if path.is_dir() {
            if should_skip_dir(name) {
                continue;
            }
            walk_repo(
                root,
                &path,
                depth + 1,
                max_depth,
                source_file_count,
                test_file_count,
                file_sizes,
                todos,
                rust_files_without_tests,
            );
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !SOURCE_EXTS.contains(&ext.as_str()) {
            continue;
        }

        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");

        let is_test = rel.contains("/tests/")
            || rel.ends_with(".test.ts")
            || rel.ends_with(".test.tsx").then_some(()).is_some()
            || rel.ends_with("_test.rs")
            || rel.ends_with("_test.go")
            || name.starts_with("test_");

        if is_test {
            *test_file_count += 1;
        } else {
            *source_file_count += 1;
        }

        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let line_count = content.lines().count();
        if line_count >= 500 && file_sizes.len() < 80 {
            file_sizes.push(FileHotspot {
                path: rel.clone(),
                lines: line_count,
            });
        }

        if ext == "rs"
            && !is_test
            && (120..=900).contains(&line_count)
            && !content.contains("#[test]")
            && !content.contains("#[tokio::test]")
            && rust_files_without_tests.len() < 15
        {
            rust_files_without_tests.push(rel.clone());
        }

        if todos.len() < 20 {
            for (idx, line) in content.lines().enumerate() {
                if todos.len() >= 20 {
                    break;
                }
                if line.contains("TODO:")
                    || line.contains("FIXME:")
                    || line.contains("XXX:")
                    || line.contains("BUG:")
                {
                    todos.push(TodoHit {
                        path: rel.clone(),
                        line: idx + 1,
                        text: line.trim().chars().take(120).collect(),
                    });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_options(
    repo_name: &str,
    ecosystems: &[String],
    has_architecture_map: bool,
    has_ci_workflows: bool,
    largest_files: &[FileHotspot],
    todos: &[TodoHit],
    rust_files_without_tests: &[String],
    ledger: Option<&ProjectLedger>,
) -> Vec<ScoutOption> {
    let mut options = Vec::new();

    if let Some(target) = rust_files_without_tests.first() {
        options.push(ScoutOption {
            id: "add-unit-tests".to_string(),
            title: format!("Agregar tests unitarios en `{}`", short_basename(target)),
            category: "testing".to_string(),
            rationale: format!(
                "`{target}` supera las 120 líneas y no contiene tests unitarios locales."
            ),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Add focused unit tests inside `{target}` covering its core logic and edge cases, run the targeted `cargo test` command, and open a PR."
            ),
            done_check: Some("cargo test -p ank-core --lib".to_string()),
        });
    }

    if let Some(todo) = todos.first() {
        options.push(ScoutOption {
            id: "resolve-todo".to_string(),
            title: format!("Resolver pendiente en `{}:{}`", short_basename(&todo.path), todo.line),
            category: "quality".to_string(),
            rationale: format!("Se encontró `{}`.", todo.text),
            impact: "medium".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Inspect `{}` around line {}, resolve the pending item (`{}`), verify with relevant tests/lint, and open a PR.",
                todo.path, todo.line, todo.text
            ),
            done_check: None,
        });
    }

    if !has_architecture_map {
        options.push(ScoutOption {
            id: "create-arch-map".to_string(),
            title: "Crear `docs/ARCHITECTURE_MAP.md`".to_string(),
            category: "docs".to_string(),
            rationale: "Un mapa conciso de módulos reduce tokens y errores en cada tarea futura de agentes.".to_string(),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Create a concise `docs/ARCHITECTURE_MAP.md` mapping the real layout, entrypoints, and verification commands of `{repo_name}`, and open a PR."
            ),
            done_check: None,
        });
    } else if let Some(big) = largest_files.first() {
        options.push(ScoutOption {
            id: "audit-hotspot".to_string(),
            title: format!("Auditar y modularizar `{}` ({} líneas)", short_basename(&big.path), big.lines),
            category: "refactor".to_string(),
            rationale: format!(
                "`{}` es el archivo más grande del repo; dividir lógica pura o agregar tests reduce regresiones.",
                big.path
            ),
            impact: "medium".to_string(),
            effort: "M".to_string(),
            execution_prompt: format!(
                "Audit `{}` ({} lines), propose and apply a safe minimal cleanup or focused test addition without breaking existing behavior, run checks, and open a PR.",
                big.path, big.lines
            ),
            done_check: None,
        });
    }

    if ecosystems.iter().any(|e| e == "rust") {
        options.push(ScoutOption {
            id: "ci-health-sweep".to_string(),
            title: "Barrido de Clippy y formato Rust".to_string(),
            category: "ci".to_string(),
            rationale: "Asegura cero warnings bajo `-D warnings -D clippy::unwrap_used` antes de mergear PRs.".to_string(),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: "Run `cargo fmt --all -- --check` and clippy check on modified crates, fix any warnings or formatting drift safely, verify tests pass, and open a PR.".to_string(),
            done_check: Some("cargo fmt --all -- --check".to_string()),
        });
    } else if !has_ci_workflows {
        options.push(ScoutOption {
            id: "add-ci-workflow".to_string(),
            title: "Agregar workflow de CI en GitHub Actions".to_string(),
            category: "ci".to_string(),
            rationale: "Permite que Aegis valide y auto-repare PRs automáticamente.".to_string(),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: "Create a minimal `.github/workflows/ci.yml` running lint/typecheck/tests for this repository, validate YAML syntax, and open a PR.".to_string(),
            done_check: None,
        });
    }

    if let Some(l) = ledger {
        for task in l
            .backlog
            .iter()
            .filter(|t| t.priority == BacklogPriority::Critical)
            .take(1)
        {
            options.insert(
                0,
                ScoutOption {
                    id: task.id.to_string(),
                    title: task.title.clone(),
                    category: task.category.clone(),
                    rationale: "Marcado como prioridad crítica en el backlog del proyecto."
                        .to_string(),
                    impact: "high".to_string(),
                    effort: "S".to_string(),
                    execution_prompt: task.scope.clone(),
                    done_check: task.done_check.clone(),
                },
            );
        }
    }

    options.truncate(4);
    options
}

fn strip_leading_context_prefix(prompt: &str) -> &str {
    let mut s = prompt.trim();
    while s.starts_with("[CONTEXT:") {
        if let Some(end) = s.find(']') {
            s = s[end + 1..].trim_start();
        } else {
            break;
        }
    }
    s
}

fn short_basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn git_output_sync(root: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scout_detects_rust_ecosystem_todos_and_untested_file() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        let mut src = String::from("// TODO: handle edge case cleanly\n");
        for i in 0..140 {
            src.push_str(&format!("pub fn f_{i}() -> usize {{ {i} }}\n"));
        }
        std::fs::write(dir.path().join("src/engine.rs"), src).unwrap();

        let report = ProjectScout::scan(dir.path(), None);
        assert!(report.ecosystems.contains(&"rust".to_string()));
        assert_eq!(report.source_file_count, 1);
        assert!(!report.todos.is_empty());
        assert!(!report.options.is_empty());
        assert!(ProjectScout::encode_options_marker(&report).starts_with("[AEGIS_PROJECT_OPTIONS:"));
    }

    #[test]
    fn scout_ignores_custom_venv_and_server_data_dirs() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "pub fn ok() {}\n").unwrap();

        std::fs::create_dir_all(dir.path().join(".venv-agy/Lib/site-packages/click")).unwrap();
        std::fs::write(
            dir.path().join(".venv-agy/Lib/site-packages/click/core.py"),
            "# TODO: vendor\n",
        )
        .unwrap();

        std::fs::create_dir_all(dir.path().join("tools/agent_sandbox/server_data")).unwrap();
        std::fs::write(
            dir.path().join("tools/agent_sandbox/server_data/foo.py"),
            "# runtime data\n",
        )
        .unwrap();

        let report = ProjectScout::scan(dir.path(), None);
        assert_eq!(report.source_file_count, 1);
        assert!(report.todos.is_empty());
    }

    #[test]
    fn extract_local_dir_and_proactive_discovery_intent() {
        let dir = tempdir().unwrap();
        let dir_str = dir.path().to_string_lossy().to_string();
        let prompt = format!(
            "[CONTEXT: Currently playing \"Song\"] Veamos qué podemos mejorar en {dir_str}"
        );
        let found = ProjectScout::extract_local_dir_from_prompt(&prompt);
        assert!(found.is_some());
        assert!(ProjectScout::is_proactive_discovery_prompt(&prompt, true));

        let mutation = format!("Trabajemos en {dir_str}. Agregá un test unitario y abrí el PR.");
        assert!(!ProjectScout::is_proactive_discovery_prompt(
            &mutation, true
        ));
    }
}
