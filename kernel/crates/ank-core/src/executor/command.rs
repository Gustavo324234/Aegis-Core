use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use thiserror::Error;

/// CORE-496: allowlist shared by the agent `execute_command` tool and SYS_EXEC.
/// Programs are matched by bare executable name (no paths, no shell wrappers).
pub const DEFAULT_ALLOWED_PROGRAMS: &[&str] = &[
    "cargo", "rustc", "npm", "pnpm", "yarn", "git", "python", "python3", "pytest", "node", "deno",
    "bun", "go", "gradle", "mvn", "make", "ls", "echo", "pwd", "cat", "head", "tail", "protoc",
];

/// Minimal non-interpreter allowlist for non-master tenants when opt-in
/// command execution is explicitly enabled. Excludes arbitrary interpreters
/// (`python`, `python3`, `node`, etc.) and raw file readers (`cat`, `head`, `tail`).
pub const NON_MASTER_ALLOWED_PROGRAMS: &[&str] = &["ls", "pwd", "echo"];

/// Default hard timeout for agent tool commands (seconds). Overridable with
/// `AEGIS_COMMAND_TIMEOUT`.
pub const DEFAULT_COMMAND_TIMEOUT_SECS: u64 = 300;

/// Maximum bytes kept per output stream (stdout / stderr).
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 8 * 1024;

const TRUNCATION_MARKER: &str = "\n\n[...truncated...]\n\n";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CommandError {
    #[error("empty command")]
    EmptyCommand,
    #[error("command '{0}' is not in the allowlist")]
    ProgramNotAllowed(String),
    #[error("shell operator or metacharacter '{0}' is not allowed")]
    ForbiddenOperator(String),
    #[error("invalid quoting: {0}")]
    InvalidQuoting(String),
    #[error("path traversal '..' is not allowed in arguments")]
    PathTraversal,
    #[error("absolute or home-relative paths are not allowed for non-master tenants")]
    AbsolutePathNotAllowed,
    #[error("working directory is outside the workspace")]
    InvalidCwd,
    #[error("command timed out after {0}s")]
    Timeout(u64),
    #[error("failed to spawn '{program}': {detail}")]
    SpawnFailed { program: String, detail: String },
    #[error("builtin command error: {0}")]
    Builtin(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Finds shell chaining/redirection/expansion metacharacters.
/// This runs before tokenization so quotes cannot hide operators either.
pub fn find_forbidden_operator(raw: &str) -> Option<String> {
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\0' => return Some("\\0".to_string()),
            '\n' => return Some("\\n".to_string()),
            '\r' => return Some("\\r".to_string()),
            ';' | '|' | '&' | '<' | '>' | '`' | '$' => {
                if (c == '&' || c == '|') && chars.peek() == Some(&c) {
                    return Some(format!("{}{}", c, c));
                }
                return Some(c.to_string());
            }
            _ => {}
        }
    }
    None
}

fn has_parent_component(arg: &str) -> bool {
    arg.split(['/', '\\']).any(|part| part == "..")
}

/// Detects absolute POSIX/Windows paths or home-directory prefixes in a CLI argument.
pub fn has_absolute_path_arg(arg: &str) -> bool {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed == "~"
        || trimmed.starts_with("~/")
        || trimmed.starts_with("~\\")
    {
        return true;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    // Also reject `--flag=/abs/path` or `--flag=C:\...`
    if let Some((_, value)) = trimmed.split_once('=') {
        return has_absolute_path_arg(value);
    }
    false
}

/// Parses a command line into argv without invoking a shell.
/// Supports single/double quotes and minimal backslash escaping.
pub fn parse_command_line(input: &str) -> Result<Vec<String>, CommandError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CommandError::EmptyCommand);
    }
    if let Some(op) = find_forbidden_operator(trimmed) {
        return Err(CommandError::ForbiddenOperator(op));
    }

    let mut argv: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut have_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = trimmed.chars().peekable();

    while let Some(c) = chars.next() {
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                token.push(c);
            }
            continue;
        }
        if in_double {
            match c {
                '"' => in_double = false,
                '\\' => match chars.peek() {
                    Some('"') | Some('\\') => {
                        if let Some(next) = chars.next() {
                            token.push(next);
                        }
                    }
                    _ => token.push('\\'),
                },
                other => token.push(other),
            }
            continue;
        }
        match c {
            '\'' => {
                in_single = true;
                have_token = true;
            }
            '"' => {
                in_double = true;
                have_token = true;
            }
            '\\' => {
                have_token = true;
                match chars.peek() {
                    Some('"') | Some('\'') | Some('\\') | Some(' ') | Some('\t') => {
                        if let Some(next) = chars.next() {
                            token.push(next);
                        }
                    }
                    _ => token.push('\\'),
                }
            }
            c if c.is_whitespace() => {
                if have_token {
                    argv.push(std::mem::take(&mut token));
                    have_token = false;
                }
            }
            other => {
                have_token = true;
                token.push(other);
            }
        }
    }

    if in_single || in_double {
        return Err(CommandError::InvalidQuoting(
            "unterminated quote".to_string(),
        ));
    }
    if have_token {
        argv.push(token);
    }
    if argv.is_empty() {
        return Err(CommandError::EmptyCommand);
    }
    Ok(argv)
}

/// Validates argv against the allowlist, shell metacharacters and path traversal.
pub fn validate_argv(argv: &[String], allowed_programs: &[&str]) -> Result<(), CommandError> {
    let Some(program) = argv.first() else {
        return Err(CommandError::EmptyCommand);
    };
    if program.trim().is_empty() {
        return Err(CommandError::EmptyCommand);
    }
    if find_forbidden_operator(program).is_some() {
        return Err(CommandError::ProgramNotAllowed(program.clone()));
    }
    if program.contains('/') || program.contains('\\') {
        return Err(CommandError::ProgramNotAllowed(program.clone()));
    }
    if !allowed_programs.iter().any(|p| *p == program) {
        return Err(CommandError::ProgramNotAllowed(program.clone()));
    }
    for arg in &argv[1..] {
        if let Some(op) = find_forbidden_operator(arg) {
            return Err(CommandError::ForbiddenOperator(op));
        }
        if has_parent_component(arg) {
            return Err(CommandError::PathTraversal);
        }
    }
    Ok(())
}

/// Validates argv against the allowlist, shell metacharacters, path traversal,
/// and (for non-master tenants) absolute/home-relative path arguments.
pub fn validate_argv_for_tenant(
    argv: &[String],
    allowed_programs: &[&str],
    is_master: bool,
) -> Result<(), CommandError> {
    validate_argv(argv, allowed_programs)?;
    if !is_master {
        for arg in &argv[1..] {
            if has_absolute_path_arg(arg) {
                return Err(CommandError::AbsolutePathNotAllowed);
            }
        }
    }
    Ok(())
}

/// Parses a command line and validates it in one step.
pub fn parse_and_validate(
    input: &str,
    allowed_programs: &[&str],
) -> Result<Vec<String>, CommandError> {
    let argv = parse_command_line(input)?;
    validate_argv(&argv, allowed_programs)?;
    Ok(argv)
}

/// Bounded UTF-8-safe truncation: keeps head + marker + tail within `max_bytes`.
pub fn truncate_output_bytes(input: &str, max_bytes: usize) -> (String, bool) {
    if input.len() <= max_bytes {
        return (input.to_string(), false);
    }
    let marker = TRUNCATION_MARKER;
    if max_bytes <= marker.len() {
        let mut end = max_bytes;
        while end > 0 && !input.is_char_boundary(end) {
            end -= 1;
        }
        return (format!("{}{}", &input[..end], marker), true);
    }
    let budget = max_bytes - marker.len();
    let head_budget = budget / 2;
    let tail_budget = budget - head_budget;

    let mut head_end = head_budget.min(input.len());
    while head_end > 0 && !input.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = input.len().saturating_sub(tail_budget);
    while tail_start < input.len() && !input.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    (
        format!("{}{}{}", &input[..head_end], marker, &input[tail_start..]),
        true,
    )
}

fn canonical_root(path: &Path) -> Result<PathBuf, CommandError> {
    path.canonicalize().map_err(|_| CommandError::InvalidCwd)
}

fn resolve_builtin_path(root: &Path, cwd: &Path, arg: &str) -> Result<PathBuf, CommandError> {
    let raw = Path::new(arg);
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        cwd.join(raw)
    };
    let canonical = candidate
        .canonicalize()
        .map_err(|e| CommandError::Builtin(format!("path '{}': {}", arg, e)))?;
    if !canonical.starts_with(root) {
        return Err(CommandError::Builtin(format!(
            "path '{}' is outside the workspace",
            arg
        )));
    }
    Ok(canonical)
}

fn run_builtin(argv: &[String], cwd: &Path, root: &Path) -> Result<CommandOutput, CommandError> {
    let program = argv[0].as_str();
    let args = &argv[1..];
    let ok = |stdout: String| CommandOutput {
        exit_code: 0,
        stdout,
        stderr: String::new(),
        stdout_truncated: false,
        stderr_truncated: false,
    };
    let fail = |stderr: String| CommandOutput {
        exit_code: 1,
        stdout: String::new(),
        stderr,
        stdout_truncated: false,
        stderr_truncated: false,
    };

    match program {
        "echo" => Ok(ok(format!("{}\n", args.join(" ")))),
        "pwd" => Ok(ok(format!("{}\n", cwd.to_string_lossy()))),
        "ls" => {
            let target_arg = args.first().map(String::as_str);
            let target = match target_arg {
                Some(arg) => match resolve_builtin_path(root, cwd, arg) {
                    Ok(p) => p,
                    Err(CommandError::Builtin(msg)) => return Ok(fail(msg)),
                    Err(e) => return Err(e),
                },
                None => cwd.to_path_buf(),
            };
            let meta = std::fs::metadata(&target)
                .map_err(|e| CommandError::Builtin(format!("ls: {}", e)))?;
            if meta.is_file() {
                return Ok(ok(format!("{}\n", target.to_string_lossy())));
            }
            let mut names: Vec<String> = std::fs::read_dir(&target)
                .map_err(|e| CommandError::Builtin(format!("ls: {}", e)))?
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            names.sort();
            let mut out = String::new();
            for name in names {
                out.push_str(&name);
                out.push('\n');
            }
            Ok(ok(out))
        }
        "cat" => {
            if args.is_empty() {
                return Ok(fail("cat: missing file operand".to_string()));
            }
            let mut out = String::new();
            for arg in args {
                let path = match resolve_builtin_path(root, cwd, arg) {
                    Ok(p) => p,
                    Err(CommandError::Builtin(msg)) => return Ok(fail(msg)),
                    Err(e) => return Err(e),
                };
                match std::fs::read(&path) {
                    Ok(bytes) => out.push_str(&String::from_utf8_lossy(&bytes)),
                    Err(e) => return Ok(fail(format!("cat: {}: {}", arg, e))),
                }
            }
            Ok(ok(out))
        }
        "head" | "tail" => {
            let mut count: usize = 10;
            let mut files: Vec<&String> = Vec::new();
            let mut i = 0;
            while i < args.len() {
                let arg = &args[i];
                if arg == "-n" {
                    let Some(value) = args.get(i + 1) else {
                        return Ok(fail(format!("{}: -n requires a number", program)));
                    };
                    match value.parse::<usize>() {
                        Ok(n) => count = n,
                        Err(_) => return Ok(fail(format!("{}: invalid -n value", program))),
                    }
                    i += 2;
                    continue;
                }
                if let Some(rest) = arg.strip_prefix('-') {
                    if let Ok(n) = rest.parse::<usize>() {
                        count = n;
                        i += 1;
                        continue;
                    }
                }
                files.push(arg);
                i += 1;
            }
            if files.is_empty() {
                return Ok(fail(format!("{}: missing file operand", program)));
            }
            let mut out = String::new();
            for file in files {
                let path = match resolve_builtin_path(root, cwd, file) {
                    Ok(p) => p,
                    Err(CommandError::Builtin(msg)) => return Ok(fail(msg)),
                    Err(e) => return Err(e),
                };
                match std::fs::read_to_string(&path) {
                    Ok(content) => {
                        let lines: Vec<&str> = content.lines().collect();
                        let selected: Vec<&str> = if program == "head" {
                            lines.iter().take(count).copied().collect()
                        } else {
                            let start = lines.len().saturating_sub(count);
                            lines.iter().skip(start).copied().collect()
                        };
                        for line in selected {
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                    Err(e) => return Ok(fail(format!("{}: {}: {}", program, file, e))),
                }
            }
            Ok(ok(out))
        }
        _ => Err(CommandError::Builtin(format!(
            "unsupported builtin '{}'",
            program
        ))),
    }
}

pub fn is_builtin_program(program: &str) -> bool {
    matches!(program, "echo" | "pwd" | "ls" | "cat" | "head" | "tail")
}

/// Single secure command execution path. No shell is ever spawned.
pub async fn run_command(
    argv: &[String],
    cwd: &Path,
    workspace_root: &Path,
    allowed_programs: &[&str],
    timeout: Duration,
    max_output_bytes: usize,
    envs: &[(&str, String)],
) -> Result<CommandOutput, CommandError> {
    validate_argv(argv, allowed_programs)?;

    let root = canonical_root(workspace_root)?;
    let cwd_canonical = cwd.canonicalize().map_err(|_| CommandError::InvalidCwd)?;
    if !cwd_canonical.starts_with(&root) || !cwd_canonical.is_dir() {
        return Err(CommandError::InvalidCwd);
    }

    let program = argv[0].as_str();
    if is_builtin_program(program) {
        let raw = run_builtin(argv, &cwd_canonical, &root)?;
        let (stdout, stdout_truncated) = truncate_output_bytes(&raw.stdout, max_output_bytes);
        let (stderr, stderr_truncated) = truncate_output_bytes(&raw.stderr, max_output_bytes);
        return Ok(CommandOutput {
            exit_code: raw.exit_code,
            stdout,
            stderr,
            stdout_truncated,
            stderr_truncated,
        });
    }

    const SAFE_HOST_ENV_KEYS: &[&str] = &[
        "PATH",
        "HOME",
        "USER",
        "USERPROFILE",
        "SYSTEMROOT",
        "WINDIR",
        "TEMP",
        "TMP",
        "PATHEXT",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "LANG",
        "LC_ALL",
        "TERM",
        "NO_COLOR",
        "COMSPEC",
    ];
    const BLOCKED_ENV_KEYS: &[&str] = &[
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "DYLD_INSERT_LIBRARIES",
        "NODE_OPTIONS",
        "PYTHONPATH",
        "RUBYOPT",
        "PERL5OPT",
    ];

    let mut cmd = tokio::process::Command::new(program);
    cmd.args(&argv[1..])
        .env_clear()
        .current_dir(&cwd_canonical)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for key in SAFE_HOST_ENV_KEYS {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    for (key, value) in envs {
        if !BLOCKED_ENV_KEYS.iter().any(|b| key.eq_ignore_ascii_case(b)) {
            cmd.env(key, value);
        }
    }

    let child = cmd.spawn().map_err(|e| CommandError::SpawnFailed {
        program: program.to_string(),
        detail: e.to_string(),
    })?;

    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            return Err(CommandError::SpawnFailed {
                program: program.to_string(),
                detail: e.to_string(),
            });
        }
        Err(_) => return Err(CommandError::Timeout(timeout.as_secs())),
    };

    let (stdout, stdout_truncated) =
        truncate_output_bytes(&String::from_utf8_lossy(&output.stdout), max_output_bytes);
    let (stderr, stderr_truncated) =
        truncate_output_bytes(&String::from_utf8_lossy(&output.stderr), max_output_bytes);

    Ok(CommandOutput {
        exit_code: output.status.code().unwrap_or(-1),
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_accepts_vector_and_rejects_unknown_or_paths() {
        let argv = parse_and_validate("cargo test --lib", DEFAULT_ALLOWED_PROGRAMS)
            .expect("cargo test should be allowed");
        assert_eq!(argv, vec!["cargo", "test", "--lib"]);

        let argv = parse_and_validate(
            "git clone --depth 1 https://x.invalid/repo r",
            DEFAULT_ALLOWED_PROGRAMS,
        )
        .expect("git clone should be allowed");
        assert_eq!(argv[0], "git");

        let err = parse_and_validate("sudo apt-get update", DEFAULT_ALLOWED_PROGRAMS)
            .expect_err("sudo must be rejected");
        assert_eq!(err, CommandError::ProgramNotAllowed("sudo".to_string()));

        let path_argv = parse_command_line("/bin/sh -c id").expect("tokenizes without shell");
        let err =
            validate_argv(&path_argv, DEFAULT_ALLOWED_PROGRAMS).expect_err("path program rejected");
        assert!(matches!(err, CommandError::ProgramNotAllowed(_)));
    }

    #[test]
    fn rejects_shell_metacharacters_and_chaining() {
        for raw in [
            "echo hi && whoami",
            "echo hi || whoami",
            "echo hi; whoami",
            "echo hi | cat",
            "echo hi > out.txt",
            "cat < in.txt",
            "echo `id`",
            "echo $(id)",
            "echo hi\nwhoami",
        ] {
            let result = parse_and_validate(raw, DEFAULT_ALLOWED_PROGRAMS);
            assert!(
                matches!(result, Err(CommandError::ForbiddenOperator(_))),
                "expected operator rejection for: {} -> {:?}",
                raw,
                result
            );
        }

        let argv = vec!["echo".to_string(), "hi;whoami".to_string()];
        assert!(matches!(
            validate_argv(&argv, DEFAULT_ALLOWED_PROGRAMS),
            Err(CommandError::ForbiddenOperator(_))
        ));

        let traversal = vec!["cat".to_string(), "../secret.txt".to_string()];
        assert_eq!(
            validate_argv(&traversal, DEFAULT_ALLOWED_PROGRAMS),
            Err(CommandError::PathTraversal)
        );
    }

    #[test]
    fn truncate_output_bytes_bounds_and_marks() {
        let long = "a".repeat(20_000);
        let (truncated, flag) = truncate_output_bytes(&long, 1024);
        assert!(flag);
        assert!(truncated.len() <= 1024);
        assert!(truncated.contains("[...truncated...]"));

        let multibyte = "á".repeat(2_000);
        let (truncated, flag) = truncate_output_bytes(&multibyte, 101);
        assert!(flag);
        assert!(truncated.len() <= 101);
        assert!(truncated.contains("[...truncated...]"));
    }

    #[tokio::test]
    async fn echo_is_bounded_by_output_limit() {
        let root = std::env::temp_dir().join(format!("aegis-cmd-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("temp dir");
        let words = "abcdefghij ".repeat(500);
        let argv = vec!["echo".to_string(), words];
        let out = run_command(
            &argv,
            &root,
            &root,
            DEFAULT_ALLOWED_PROGRAMS,
            Duration::from_secs(5),
            128,
            &[],
        )
        .await
        .expect("echo builtin should run");
        assert_eq!(out.exit_code, 0);
        assert!(out.stdout_truncated);
        assert!(out.stdout.len() <= 128);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn timeout_is_real_and_kills_the_child() {
        let root = std::env::temp_dir().join(format!("aegis-cmd-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("temp dir");
        let script = root.join("sleep_test.py");
        std::fs::write(&script, "import time\ntime.sleep(10)\n").expect("write script");
        let py = if cfg!(windows) { "python" } else { "python3" };
        let argv = vec![py.to_string(), "sleep_test.py".to_string()];
        let started = std::time::Instant::now();
        let result = run_command(
            &argv,
            &root,
            &root,
            DEFAULT_ALLOWED_PROGRAMS,
            Duration::from_secs(1),
            1024,
            &[],
        )
        .await;
        assert!(
            matches!(result, Err(CommandError::Timeout(1))),
            "unexpected result: {:?}",
            result
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timeout took too long"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
