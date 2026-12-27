use std::collections::HashSet;
use std::path::Path;

const GUARDED_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "json", "toml", "yaml", "yml",
];

/// Refuses suspiciously truncated full-file rewrites on source/config files
/// when an existing balanced file of >= 30 lines shrinks below 55% of its line
/// count AND the candidate leaves braces/parens/brackets unclosed.
pub fn check_truncated_write(
    path: &Path,
    existing: Option<&str>,
    candidate: &str,
) -> Result<(), String> {
    let Some(old) = existing else {
        return Ok(());
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !GUARDED_EXTENSIONS.contains(&ext.as_str()) {
        return Ok(());
    }

    let old_lines = old.lines().count();
    let new_lines = candidate.lines().count();
    if old_lines < 30 {
        return Ok(());
    }
    if new_lines * 100 >= old_lines * 55 {
        return Ok(());
    }

    let old_balanced = delimiters_balanced(old);
    let new_balanced = delimiters_balanced(candidate);
    if old_balanced && !new_balanced {
        return Err(format!(
            "Refused truncated write: existing file has {old_lines} balanced lines, candidate has only {new_lines} lines with unclosed delimiters. Nothing was written."
        ));
    }

    Ok(())
}

/// Fast lexical delimiter balance checker that ignores string literals and
/// common single-line (`//`, `#`) / block (`/* ... */`) comments.
pub fn delimiters_balanced(src: &str) -> bool {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<u8> = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut escaped = false;

    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();

        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if b == b'*' && next == Some(b'/') {
                in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if in_double {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if in_single {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }

        if b == b'/' && next == Some(b'/') {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if b == b'/' && next == Some(b'*') {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if b == b'"' {
            in_double = true;
            i += 1;
            continue;
        }
        if b == b'\'' {
            // Avoid tripping on Rust lifetimes like &'a str by only entering
            // single-quote mode when a closing quote appears within 4 bytes.
            let lookahead = &bytes[i + 1..(i + 5).min(bytes.len())];
            if lookahead.contains(&b'\'') {
                in_single = true;
            }
            i += 1;
            continue;
        }

        match b {
            b'{' | b'(' | b'[' => stack.push(b),
            b'}' => {
                if stack.pop() != Some(b'{') {
                    return false;
                }
            }
            b')' => {
                if stack.pop() != Some(b'(') {
                    return false;
                }
            }
            b']' => {
                if stack.pop() != Some(b'[') {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }

    stack.is_empty() && !in_double && !in_block_comment
}

/// Produces an actionable hint when an LLM tries shell operators or
/// non-whitelisted shell builtins against Aegis's argv-only `execute_command`.
pub fn shell_mismatch_hint(command: &str, err_detail: &str) -> Option<String> {
    let trimmed = command.trim();
    let lower = trimmed.to_ascii_lowercase();
    let err_lower = err_detail.to_ascii_lowercase();

    if trimmed.contains("&&") || trimmed.contains("||") || trimmed.contains(';') {
        return Some(
            "execute_command runs a single whitelisted binary via argv without a shell. Split chained commands into separate execute_command calls.".to_string(),
        );
    }
    if trimmed.contains('|') || trimmed.contains('>') || trimmed.contains('<') {
        return Some(
            "Pipes and redirections are rejected (no shell). Run the command directly and inspect the returned stdout/stderr fields.".to_string(),
        );
    }

    let first = trimmed.split_whitespace().next().unwrap_or("");
    match first {
        "cd" => {
            return Some(
                "Do not run 'cd'. Pass the target folder using the `cwd` parameter of execute_command.".to_string(),
            );
        }
        "grep" | "rg" | "find" | "dir" => {
            return Some(
                "Use `list_files` and `read_file` tools instead of grep/rg/find/dir in execute_command.".to_string(),
            );
        }
        "rm" | "del" | "mv" | "cp" | "mkdir" | "touch" => {
            return Some(
                "Mutating shell utilities are not in the allowlist. Use `write_file` or `manage_git_pr` instead.".to_string(),
            );
        }
        "bash" | "sh" | "cmd" | "powershell" | "pwsh" => {
            return Some(
                "Shell wrappers are disabled. Invoke the whitelisted program directly (e.g. `cargo`, `git`, `npm`, `node`, `python`).".to_string(),
            );
        }
        _ => {}
    }

    if err_lower.contains("not allowed") && lower.contains("head ") {
        return Some(
            "Use `read_file` with `offset` and `length` to inspect partial file contents."
                .to_string(),
        );
    }

    None
}

/// Detects stagnant agent loops where consecutive steps neither mutate state
/// nor observe novel tool output signatures.
#[derive(Debug, Clone)]
pub struct NoProgressDetector {
    max_stagnant_steps: usize,
    stagnant_steps: usize,
    seen_signatures: HashSet<u64>,
}

impl NoProgressDetector {
    pub fn new(max_stagnant_steps: usize) -> Self {
        Self {
            max_stagnant_steps: max_stagnant_steps.max(2),
            stagnant_steps: 0,
            seen_signatures: HashSet::new(),
        }
    }

    /// Returns `true` when the agent has hit `max_stagnant_steps` without progress.
    pub fn observe_step(&mut self, mutated_state: bool, output_signature: u64) -> bool {
        if mutated_state {
            self.stagnant_steps = 0;
            self.seen_signatures.insert(output_signature);
            return false;
        }
        if self.seen_signatures.insert(output_signature) {
            self.stagnant_steps = 0;
            return false;
        }
        self.stagnant_steps += 1;
        self.stagnant_steps >= self.max_stagnant_steps
    }

    pub fn stagnant_steps(&self) -> usize {
        self.stagnant_steps
    }
}

/// FNV-1a 64-bit hash helper for deterministic output signatures without extra deps.
pub fn fnv1a_signature(parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for part in parts {
        for b in part.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Cached check for whether `sccache` is available on `PATH` to accelerate Rust builds.
pub fn has_sccache() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        std::process::Command::new("sccache")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn truncated_write_guard_refuses_cutoff_source_file() {
        let mut existing = String::from("pub fn sample() {\n");
        for i in 0..40 {
            existing.push_str(&format!("    let _x_{i} = {i};\n"));
        }
        existing.push_str("}\n");

        let cutoff = "pub fn sample() {\n    let _x_0 = 0;\n";
        let res = check_truncated_write(Path::new("src/lib.rs"), Some(&existing), cutoff);
        assert!(res.is_err());

        let valid_refactor = "pub fn sample() {\n    let _x = 1;\n}\n";
        assert!(
            check_truncated_write(Path::new("src/lib.rs"), Some(&existing), valid_refactor).is_ok()
        );
    }

    #[test]
    fn shell_mismatch_hints_cover_common_mistakes() {
        assert!(shell_mismatch_hint("cargo fmt && cargo test", "forbidden").is_some());
        assert!(shell_mismatch_hint("cd kernel", "not allowed").is_some());
        assert!(shell_mismatch_hint("grep foo src/main.rs", "not allowed").is_some());
        assert!(shell_mismatch_hint("powershell -c ls", "not allowed").is_some());
        assert!(shell_mismatch_hint("cargo test --lib", "exit 101").is_none());
    }

    #[test]
    fn no_progress_detector_resets_on_mutation_and_trips_when_stagnant() {
        let mut det = NoProgressDetector::new(3);
        let sig = fnv1a_signature(&["read_file", "same output"]);
        assert!(!det.observe_step(false, sig));
        assert!(!det.observe_step(false, sig));
        assert!(!det.observe_step(false, sig));
        assert!(det.observe_step(false, sig));

        assert!(!det.observe_step(true, sig));
        assert_eq!(det.stagnant_steps(), 0);
    }
}
