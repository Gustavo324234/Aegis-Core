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
pub struct CodeSmellHit {
    pub path: String,
    pub line: usize,
    pub kind: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenTicketHit {
    pub id: String,
    pub title: String,
    pub status: String,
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
    #[serde(default)]
    pub panic_risks: Vec<CodeSmellHit>,
    #[serde(default)]
    pub security_smells: Vec<CodeSmellHit>,
    #[serde(default)]
    pub open_tickets: Vec<OpenTicketHit>,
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
        let mut panic_risks: Vec<CodeSmellHit> = Vec::new();
        let mut security_smells: Vec<CodeSmellHit> = Vec::new();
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
            &mut panic_risks,
            &mut security_smells,
            &mut rust_files_without_tests,
        );

        file_sizes.sort_by_key(|a| std::cmp::Reverse(a.lines));
        let largest_files: Vec<FileHotspot> = file_sizes.into_iter().take(5).collect();
        todos.truncate(10);
        panic_risks.truncate(15);
        security_smells.truncate(15);
        let open_tickets = scan_open_tickets(project_root);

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
            &panic_risks,
            &security_smells,
            &open_tickets,
            &rust_files_without_tests,
            ledger,
        );

        let mut followups = Vec::new();
        if let Some(first) = options.first() {
            followups.push(FollowupSuggestion {
                label: "Arreglar el #1 ahora".to_string(),
                prompt: first.execution_prompt.clone(),
            });
            followups.push(FollowupSuggestion {
                label: "Arreglar todos los hallazgos".to_string(),
                prompt: "Sí, arreglá todos los hallazgos del plan que me propusiste".to_string(),
            });
        }
        followups.push(FollowupSuggestion {
            label: "Ver backlog y Playbook".to_string(),
            prompt: "Mostrame el backlog pendiente y las reglas aprendidas en el Playbook de este proyecto.".to_string(),
        });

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
            panic_risks,
            security_smells,
            open_tickets,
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
        if stripped
            .lines()
            .any(|l| l.trim_start().to_ascii_lowercase().starts_with("verify:"))
        {
            return false;
        }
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
            "revisá todo el proyecto",
            "revisa todo el proyecto",
            "revisá el código",
            "revisa el codigo",
            "escaneá el proyecto",
            "escanea el proyecto",
            "buscá bugs",
            "busca bugs",
            "buscar bugs",
            "buscá mejoras",
            "busca mejoras",
            "buscar mejoras",
            "encontrá bugs",
            "encontra bugs",
            "encontrá errores",
            "encontra errores",
            "qué bugs tiene",
            "que bugs tiene",
            "planificá mejoras",
            "planifica mejoras",
            "planificá qué",
            "planifica que",
        ];
        if direct_discovery.iter().any(|k| lower.contains(k)) {
            return true;
        }
        let mentions_project = has_local_dir_in_prompt
            || ["proyecto", "repositorio", "repo", "workspace", "carpeta"]
                .iter()
                .any(|k| lower.contains(k));
        let discovery_verbs = [
            "mejorar",
            "mejoras",
            "opciones",
            "auditar",
            "auditá",
            "audita",
            "backlog",
            "veamos",
            "bugs",
            "errores",
            "planificar",
            "planificá",
            "planifica",
            "revisar",
            "revisá",
            "revisa",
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

        if !report.panic_risks.is_empty() {
            out.push_str(&format!(
                "\n- **Riesgos de pánico Rust (`.unwrap`/`.expect`/`panic!`):** {} (ej. `{}:{}` — `{}`)",
                report.panic_risks.len(),
                report.panic_risks[0].path,
                report.panic_risks[0].line,
                report.panic_risks[0].kind
            ));
        }
        if !report.security_smells.is_empty() {
            out.push_str(&format!(
                "\n- **Alertas de seguridad/fiabilidad:** {} (ej. `{}:{}` — `{}`)",
                report.security_smells.len(),
                report.security_smells[0].path,
                report.security_smells[0].line,
                report.security_smells[0].kind
            ));
        }
        if let Some(top) = report.largest_files.first() {
            out.push_str(&format!(
                "\n- **Archivo más grande:** `{}` ({} líneas)",
                top.path, top.lines
            ));
        }
        if !report.todos.is_empty() {
            out.push_str(&format!(
                "\n- **BUG/TODO/FIXME detectados:** {} (ej. `{}:{}`)",
                report.todos.len(),
                report.todos[0].path,
                report.todos[0].line
            ));
        }
        if !report.open_tickets.is_empty() {
            out.push_str(&format!(
                "\n- **Tickets abiertos:** {} (ej. `{}` — {})",
                report.open_tickets.len(),
                report.open_tickets[0].id,
                report.open_tickets[0].title
            ));
        }
        if !report.options.is_empty() {
            out.push_str("\n\n### Plan propuesto");
            for (idx, opt) in report.options.iter().enumerate() {
                out.push_str(&format!(
                    "\n{}. **[{}] {}** — {} *(impacto: {}, esfuerzo: {})*",
                    idx + 1,
                    opt.category,
                    opt.title,
                    opt.rationale,
                    opt.impact,
                    opt.effort
                ));
            }
        }
        out
    }

    /// Saves the latest proposed scout options for a tenant (30-min TTL) so the
    /// user can approve them with a short natural-language reply.
    pub fn remember_proposed_options(tenant_id: &str, options: &[ScoutOption]) {
        if tenant_id.trim().is_empty() || options.is_empty() {
            return;
        }
        let cache = proposed_options_cache();
        if let Ok(mut guard) = cache.lock() {
            guard.insert(
                tenant_id.trim().to_string(),
                (std::time::Instant::now(), options.to_vec()),
            );
        }
    }

    /// Resolves natural-language approval of previously proposed options
    /// (e.g. "sí, arreglá el 1", "dale con el 1 y el 3", "arreglalos todos").
    /// Consumes the approved entries so they cannot be dispatched twice.
    pub fn resolve_plan_approval(tenant_id: &str, prompt: &str) -> Option<Vec<ScoutOption>> {
        let key = tenant_id.trim();
        if key.is_empty() {
            return None;
        }
        let norm = normalize_approval_text(prompt);
        if norm.is_empty() || norm.len() > 140 {
            return None;
        }
        let negative_markers = ["no ", "ninguno", "ninguna", "despues", "luego", "cancela"];
        if norm == "no" || negative_markers.iter().any(|m| norm.contains(m)) {
            return None;
        }

        let cache = proposed_options_cache();
        let mut guard = cache.lock().ok()?;
        let (stored_at, options) = guard.get(key)?.clone();
        if stored_at.elapsed() > std::time::Duration::from_secs(30 * 60) || options.is_empty() {
            guard.remove(key);
            return None;
        }

        let all_phrases = [
            "arregla todos",
            "arreglalos todos",
            "arregla todo",
            "arreglalos",
            "si arregla todos",
            "si arreglalos",
            "dale con todos",
            "fix all",
            "si hacelo",
            "si arregla esos",
            "arregla esos bugs",
            "todos",
            "si dale",
        ];
        let wants_all = all_phrases.iter().any(|p| norm == *p || norm.contains(p));

        let mut selected_indices: Vec<usize> = Vec::new();
        if wants_all {
            selected_indices.extend(0..options.len());
        } else {
            let approval_hint = [
                "si", "dale", "arregla", "hace", "ejecuta", "lanza", "opcion", "punto", "el",
                "los", "las", "fix",
            ]
            .iter()
            .any(|w| norm.split_whitespace().any(|t| t == *w))
                || prompt.contains('#');
            if !approval_hint {
                return None;
            }
            for tok in norm.split_whitespace() {
                if let Ok(num) = tok.parse::<usize>() {
                    if (1..=options.len()).contains(&num) {
                        let idx = num - 1;
                        if !selected_indices.contains(&idx) {
                            selected_indices.push(idx);
                        }
                    }
                }
            }
        }

        if selected_indices.is_empty() {
            return None;
        }
        selected_indices.truncate(3);

        let approved: Vec<ScoutOption> = selected_indices
            .iter()
            .filter_map(|&idx| options.get(idx).cloned())
            .collect();
        let remaining: Vec<ScoutOption> = options
            .into_iter()
            .enumerate()
            .filter(|(idx, _)| !selected_indices.contains(idx))
            .map(|(_, opt)| opt)
            .collect();

        if remaining.is_empty() {
            guard.remove(key);
        } else {
            guard.insert(key.to_string(), (stored_at, remaining));
        }

        (!approved.is_empty()).then_some(approved)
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
    lower.starts_with("target-")
        || lower == "scratch"
        || lower.contains("venv")
        || lower.contains("site-packages")
        || lower.contains("node_modules")
        || lower.contains("server_data")
        || lower.contains("dev_data")
        || lower == "target"
        || lower == "__pycache__"
}

/// Strips double- and single-quoted string literals so patterns like `.unwrap()`
/// or `BUG:` inside prompt text or detector code do not trigger false positives.
fn strip_string_literals(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            // Preserve Rust lifetime syntax like `'a` (not closed by a quote soon).
            if ch == '\'' {
                let mut look = chars.clone();
                let c1 = look.next();
                let c2 = look.next();
                if matches!(c1, Some(c) if c.is_ascii_alphabetic() || c == '_') && c2 != Some('\'')
                {
                    out.push(ch);
                    continue;
                }
            }
            in_quote = Some(ch);
            continue;
        }
        out.push(ch);
    }
    out
}

/// Returns the comment portion of a line (if any) outside string literals so
/// `BUG:`/`TODO:`/`FIXME:` detectors only match real comments.
fn comment_tail(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*') {
        return Some(trimmed);
    }
    if let Some(pos) = trimmed.find("/*") {
        let prefix = strip_string_literals(&trimmed[..pos]);
        if !prefix.is_empty() && prefix.trim().len() == trimmed[..pos].trim().len() {
            return Some(&trimmed[pos..]);
        }
    }
    let bytes = trimmed.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    for i in 0..bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            continue;
        }
        if (b == b'/' && bytes.get(i + 1) == Some(&b'/')) || b == b'#' {
            return trimmed.get(i..);
        }
    }
    None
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
    panic_risks: &mut Vec<CodeSmellHit>,
    security_smells: &mut Vec<CodeSmellHit>,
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
                panic_risks,
                security_smells,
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
            || rel.ends_with(".test.tsx")
            || rel.ends_with("_test.rs")
            || rel.ends_with("_test.go")
            || name.starts_with("test_")
            || name == "tests.rs";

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

        if ext == "rs" && !is_test && panic_risks.len() < 15 {
            for (idx, line) in content.lines().enumerate() {
                if panic_risks.len() >= 15 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.starts_with("#[cfg(test)]") {
                    break;
                }
                if trimmed.starts_with("//") || trimmed.starts_with('*') {
                    continue;
                }
                let code_only = strip_string_literals(trimmed);
                let kind = if code_only.contains(".unwrap()") {
                    Some(".unwrap()")
                } else if code_only.contains(".expect(") {
                    Some(".expect()")
                } else if code_only.contains("panic!(") {
                    Some("panic!()")
                } else if code_only.contains("todo!(") {
                    Some("todo!()")
                } else if code_only.contains("unimplemented!(") {
                    Some("unimplemented!()")
                } else {
                    None
                };
                if let Some(k) = kind {
                    panic_risks.push(CodeSmellHit {
                        path: rel.clone(),
                        line: idx + 1,
                        kind: k.to_string(),
                        snippet: trimmed.chars().take(110).collect(),
                    });
                }
            }
        }

        if !is_test && security_smells.len() < 15 {
            let is_js = matches!(ext.as_str(), "ts" | "tsx" | "js" | "jsx");
            let is_py = ext == "py";
            if is_js || is_py {
                for (idx, line) in content.lines().enumerate() {
                    if security_smells.len() >= 15 {
                        break;
                    }
                    let trimmed = line.trim();
                    if trimmed.starts_with("//") || trimmed.starts_with('#') {
                        continue;
                    }
                    let code_only = strip_string_literals(trimmed);
                    let kind = if is_js && code_only.contains("dangerouslySetInnerHTML") {
                        Some("dangerouslySetInnerHTML")
                    } else if is_js && code_only.contains("innerHTML =") {
                        Some("innerHTML =")
                    } else if is_js && code_only.contains("eval(") {
                        Some("eval()")
                    } else if is_py && code_only.contains("shell=True") {
                        Some("shell=True")
                    } else {
                        None
                    };
                    if let Some(k) = kind {
                        security_smells.push(CodeSmellHit {
                            path: rel.clone(),
                            line: idx + 1,
                            kind: k.to_string(),
                            snippet: trimmed.chars().take(110).collect(),
                        });
                    }
                }
            }
        }

        if todos.len() < 20 {
            for (idx, line) in content.lines().enumerate() {
                if todos.len() >= 20 {
                    break;
                }
                if let Some(comment) = comment_tail(line) {
                    let clean_comment = strip_backtick_spans(comment);
                    if contains_marker_token(&clean_comment, "BUG:")
                        || contains_marker_token(&clean_comment, "TODO:")
                        || contains_marker_token(&clean_comment, "FIXME:")
                        || contains_marker_token(&clean_comment, "XXX:")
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
}

fn scan_open_tickets(project_root: &Path) -> Vec<OpenTicketHit> {
    let path = project_root.join("governance/TICKETS_MASTER.md");
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for line in content.lines() {
        if hits.len() >= 5 {
            break;
        }
        if !line.contains("CORE-") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("done") || line.contains("[x]") || line.contains("[X]") {
            continue;
        }
        let is_open = lower.contains("todo")
            || lower.contains("in progress")
            || lower.contains("pending")
            || line.contains("[ ]");
        if !is_open {
            continue;
        }
        if let Some(pos) = line.find("CORE-") {
            let rest = &line[pos..];
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            let title: String = line.replace('|', " ").trim().chars().take(90).collect();
            let status = if lower.contains("in progress") {
                "In Progress"
            } else {
                "Todo"
            };
            hits.push(OpenTicketHit {
                id,
                title,
                status: status.to_string(),
            });
        }
    }
    hits
}

fn contains_marker_token(text: &str, marker: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = text[start..].find(marker) {
        let abs = start + rel;
        let boundary_ok = if abs == 0 {
            true
        } else {
            text[..abs]
                .chars()
                .next_back()
                .map(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .unwrap_or(true)
        };
        if boundary_ok {
            return true;
        }
        start = abs + marker.len();
    }
    false
}

fn strip_backtick_spans(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tick = false;
    for ch in input.chars() {
        if ch == '`' {
            in_tick = !in_tick;
            continue;
        }
        if !in_tick {
            out.push(ch);
        }
    }
    out
}

fn rust_clippy_verify_for_path(rel_path: &str) -> String {
    let pkg = rel_path
        .strip_prefix("kernel/crates/")
        .and_then(|rest| rest.split('/').next())
        .filter(|name| !name.is_empty())
        .unwrap_or("ank-core");
    format!(
        "VERIFY: cargo fmt --all -- --check\nVERIFY: cargo clippy -p {pkg} -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err"
    )
}

#[allow(clippy::too_many_arguments)]
fn build_options(
    repo_name: &str,
    ecosystems: &[String],
    has_architecture_map: bool,
    has_ci_workflows: bool,
    largest_files: &[FileHotspot],
    todos: &[TodoHit],
    panic_risks: &[CodeSmellHit],
    security_smells: &[CodeSmellHit],
    open_tickets: &[OpenTicketHit],
    rust_files_without_tests: &[String],
    ledger: Option<&ProjectLedger>,
) -> Vec<ScoutOption> {
    let mut options = Vec::new();
    let has_rust = ecosystems.iter().any(|e| e == "rust");
    let default_rust_verify = rust_clippy_verify_for_path("");

    if let Some(hit) = panic_risks.first() {
        let rust_verify = rust_clippy_verify_for_path(&hit.path);
        options.push(ScoutOption {
            id: "fix-panic-risk".to_string(),
            title: format!(
                "Eliminar `{}` en `{}:{}`",
                hit.kind,
                short_basename(&hit.path),
                hit.line
            ),
            category: "bug".to_string(),
            rationale: format!(
                "Código Rust de producción puede hacer panic (`{}`).",
                hit.snippet
            ),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Replace the `{}` risk in `{}` around line {} (`{}`) with proper error propagation or safe handling without changing behavior, and add a focused unit test if appropriate.\n{rust_verify}",
                hit.kind, hit.path, hit.line, hit.snippet
            ),
            done_check: Some("cargo fmt --all -- --check".to_string()),
        });
    }

    if let Some(hit) = security_smells.first() {
        let verify_line = if hit.path.ends_with(".py") {
            format!("VERIFY: python -m py_compile {}", hit.path)
        } else {
            "VERIFY: npm --prefix shell/ui run lint".to_string()
        };
        options.push(ScoutOption {
            id: "fix-security-smell".to_string(),
            title: format!(
                "Endurecer `{}` en `{}:{}`",
                hit.kind,
                short_basename(&hit.path),
                hit.line
            ),
            category: "security".to_string(),
            rationale: format!("Se detectó patrón riesgoso (`{}`).", hit.snippet),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Review and safely harden `{}` in `{}` around line {} (`{}`) without breaking existing behavior.\n{verify_line}",
                hit.kind, hit.path, hit.line, hit.snippet
            ),
            done_check: None,
        });
    }

    if let Some(todo) = todos.first() {
        let category = if todo.text.contains("BUG:") || todo.text.contains("FIXME:") {
            "bug"
        } else {
            "quality"
        };
        let verify_line = if todo.path.ends_with(".rs") {
            rust_clippy_verify_for_path(&todo.path)
        } else if todo.path.ends_with(".ts") || todo.path.ends_with(".tsx") {
            "VERIFY: npm --prefix shell/ui run lint".to_string()
        } else {
            "VERIFY: cargo fmt --all -- --check".to_string()
        };
        options.push(ScoutOption {
            id: "resolve-todo".to_string(),
            title: format!(
                "Resolver pendiente en `{}:{}`",
                short_basename(&todo.path),
                todo.line
            ),
            category: category.to_string(),
            rationale: format!("Se encontró `{}`.", todo.text),
            impact: "medium".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Inspect `{}` around line {}, resolve the pending item (`{}`), and verify with relevant checks.\n{verify_line}",
                todo.path, todo.line, todo.text
            ),
            done_check: None,
        });
    }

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
                "Add focused unit tests inside `{target}` covering its core logic and edge cases.\nVERIFY: cargo fmt --all -- --check\nVERIFY: cargo test -p ank-core --lib"
            ),
            done_check: Some("cargo test -p ank-core --lib".to_string()),
        });
    }

    if let Some(ticket) = open_tickets.first() {
        options.push(ScoutOption {
            id: ticket.id.to_ascii_lowercase(),
            title: format!("Avanzar ticket `{}`", ticket.id),
            category: "roadmap".to_string(),
            rationale: format!("Pendiente en `TICKETS_MASTER.md`: {}", ticket.title),
            impact: "medium".to_string(),
            effort: "M".to_string(),
            execution_prompt: format!(
                "Inspect ticket `{}` ({}) in `governance/TICKETS_MASTER.md`, implement the minimal safe change required, and run relevant verification.\n{}",
                ticket.id,
                ticket.title,
                if has_rust {
                    default_rust_verify.as_str()
                } else {
                    "VERIFY: npm --prefix shell/ui run lint"
                }
            ),
            done_check: None,
        });
    } else if !has_architecture_map {
        options.push(ScoutOption {
            id: "create-arch-map".to_string(),
            title: "Crear `docs/ARCHITECTURE_MAP.md`".to_string(),
            category: "docs".to_string(),
            rationale: "Un mapa conciso de módulos reduce tokens y errores en cada tarea futura de agentes.".to_string(),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: format!(
                "Create a concise `docs/ARCHITECTURE_MAP.md` mapping the real layout, entrypoints, and verification commands of `{repo_name}`.\nVERIFY: git status --short"
            ),
            done_check: None,
        });
    } else if let Some(big) = largest_files.first() {
        let verify_line = if big.path.ends_with(".rs") {
            rust_clippy_verify_for_path(&big.path)
        } else {
            "VERIFY: npm --prefix shell/ui run lint".to_string()
        };
        options.push(ScoutOption {
            id: "audit-hotspot".to_string(),
            title: format!(
                "Auditar y modularizar `{}` ({} líneas)",
                short_basename(&big.path),
                big.lines
            ),
            category: "refactor".to_string(),
            rationale: format!(
                "`{}` es el archivo más grande del repo; dividir lógica pura o agregar tests reduce regresiones.",
                big.path
            ),
            impact: "medium".to_string(),
            effort: "M".to_string(),
            execution_prompt: format!(
                "Audit `{}` ({} lines), apply a safe minimal cleanup or focused test addition without breaking existing behavior.\n{verify_line}",
                big.path, big.lines
            ),
            done_check: None,
        });
    }

    if !has_ci_workflows && options.len() < 5 {
        options.push(ScoutOption {
            id: "add-ci-workflow".to_string(),
            title: "Agregar workflow de CI en GitHub Actions".to_string(),
            category: "ci".to_string(),
            rationale: "Permite que Aegis valide y auto-repare PRs automáticamente.".to_string(),
            impact: "high".to_string(),
            effort: "S".to_string(),
            execution_prompt: "Create a minimal `.github/workflows/ci.yml` running lint/typecheck/tests for this repository and validate YAML syntax.\nVERIFY: git status --short".to_string(),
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

    options.truncate(5);
    options
}

type ProposedPlanCache =
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<ScoutOption>)>>;

fn proposed_options_cache() -> &'static ProposedPlanCache {
    static CACHE: std::sync::OnceLock<ProposedPlanCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn normalize_approval_text(prompt: &str) -> String {
    strip_leading_context_prefix(prompt)
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            ',' | ';' | '.' | '!' | '?' | '#' | '(' | ')' | ':' => ' ',
            _ => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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

    #[test]
    fn scout_detects_non_test_unwrap_and_ignores_cfg_test() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/lib.rs"),
            "pub fn bad(x: Option<i32>) -> i32 {\n    x.unwrap()\n}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn ok() { let _ = Some(1).unwrap(); }\n}\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("target-temp/debug")).unwrap();
        std::fs::write(
            dir.path().join("target-temp/debug/junk.rs"),
            "pub fn ignored() { None::<i32>.unwrap(); }\n",
        )
        .unwrap();

        let report = ProjectScout::scan(dir.path(), None);
        assert_eq!(report.panic_risks.len(), 1);
        assert_eq!(report.panic_risks[0].path, "src/lib.rs");
        assert_eq!(report.panic_risks[0].line, 2);
        assert!(report.options[0].execution_prompt.contains("VERIFY:"));
    }

    #[test]
    fn scout_detects_proactive_bug_hunting_prompts() {
        assert!(ProjectScout::is_proactive_discovery_prompt(
            "revisá el proyecto y buscá bugs",
            false
        ));
        assert!(ProjectScout::is_proactive_discovery_prompt(
            "encontrá mejoras en el repo",
            false
        ));
        assert!(!ProjectScout::is_proactive_discovery_prompt(
            "Fix bug\nVERIFY: cargo test",
            false
        ));
    }

    #[test]
    fn plan_approval_resolves_indices_and_all_and_consumes_approved() {
        let tenant = "unit-test-scout-approval";
        let opts = vec![
            ScoutOption {
                id: "opt-1".to_string(),
                title: "Fix unwrap".to_string(),
                category: "bug".to_string(),
                rationale: "panic risk".to_string(),
                impact: "high".to_string(),
                effort: "S".to_string(),
                execution_prompt: "Fix #1\nVERIFY: cargo fmt --all -- --check".to_string(),
                done_check: None,
            },
            ScoutOption {
                id: "opt-2".to_string(),
                title: "Add test".to_string(),
                category: "testing".to_string(),
                rationale: "missing coverage".to_string(),
                impact: "high".to_string(),
                effort: "S".to_string(),
                execution_prompt: "Fix #2\nVERIFY: cargo fmt --all -- --check".to_string(),
                done_check: None,
            },
        ];

        ProjectScout::remember_proposed_options(tenant, &opts);
        assert!(ProjectScout::resolve_plan_approval(tenant, "no, gracias").is_none());

        let picked = ProjectScout::resolve_plan_approval(tenant, "sí, arreglá el 1").unwrap();
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].id, "opt-1");

        // Remaining option #2 can now be approved with "todos".
        let rest = ProjectScout::resolve_plan_approval(tenant, "arreglalos todos").unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].id, "opt-2");

        // Cache is now empty.
        assert!(ProjectScout::resolve_plan_approval(tenant, "todos").is_none());
    }

    #[test]
    fn scout_ignores_string_literals_and_scratch_dir() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/detector.rs"),
            concat!(
                "pub fn prompt(line: &str) -> bool {\n",
                "    let s = \"never use .unwrap() or BUG: here\";\n",
                "    line.contains(\"BUG:\") && !s.is_empty()\n",
                "}\n",
                "/// Mentioning `BUG:` inside a doc comment must be ignored.\n",
                "// FIX CORE-BUG: historical note must not trigger.\n",
                "// FIXME: real comment to fix\n",
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        std::fs::write(
            dir.path().join("scratch/tmp.py"),
            "import subprocess\nsubprocess.run('ls', shell=True)\n",
        )
        .unwrap();

        let report = ProjectScout::scan(dir.path(), None);
        assert!(
            report.panic_risks.is_empty(),
            "string literals must not trigger panic_risks: {:?}",
            report.panic_risks
        );
        assert!(
            report.security_smells.is_empty(),
            "scratch/ must be skipped: {:?}",
            report.security_smells
        );
        assert_eq!(report.todos.len(), 1);
        assert!(report.todos[0].text.contains("FIXME: real comment"));
        assert!(
            rust_clippy_verify_for_path("kernel/crates/ank-http/src/citadel.rs")
                .contains("cargo clippy -p ank-http ")
        );
    }
}
