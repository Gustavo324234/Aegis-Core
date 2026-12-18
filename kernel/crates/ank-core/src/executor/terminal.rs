use crate::executor::command::{
    run_command, validate_argv, CommandError, DEFAULT_MAX_OUTPUT_BYTES,
};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub enum LineKind {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, Serialize)]
pub struct TerminalLine {
    pub kind: LineKind,
    pub content: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

pub struct TerminalExecutor {
    project_root: PathBuf,
    allowed_commands: Vec<String>,
    timeout_secs: u64,
}

impl TerminalExecutor {
    pub fn new(project_root: PathBuf, allowed_commands: Vec<String>) -> Self {
        Self {
            project_root,
            allowed_commands,
            timeout_secs: 300,
        }
    }

    /// CORE-496: ejecuta en el camino seguro compartido (argv, sin shell).
    /// Retorna el exit code y envía las líneas de salida por `tx`.
    pub async fn exec(
        &self,
        command: &str,
        args: &[&str],
        tx: mpsc::Sender<TerminalLine>,
    ) -> anyhow::Result<i32> {
        let mut argv = vec![command.to_string()];
        argv.extend(args.iter().map(|a| a.to_string()));

        let allowed: Vec<&str> = self.allowed_commands.iter().map(String::as_str).collect();
        validate_argv(&argv, &allowed).map_err(|e| match e {
            CommandError::ProgramNotAllowed(p) => {
                anyhow::anyhow!("Command '{}' is not in the terminal allowlist", p)
            }
            other => anyhow::anyhow!("{}", other),
        })?;

        if command == "git" {
            let allowed_git_subcmds = [
                "status", "log", "diff", "branch", "checkout", "add", "commit", "push", "pull",
                "fetch",
            ];
            if let Some(subcmd) = args.first() {
                if !allowed_git_subcmds.contains(subcmd) {
                    anyhow::bail!("git subcommand '{}' not allowed", subcmd);
                }
            }
        }

        let output = match run_command(
            &argv,
            &self.project_root,
            &self.project_root,
            &allowed,
            Duration::from_secs(self.timeout_secs),
            DEFAULT_MAX_OUTPUT_BYTES,
            &[],
        )
        .await
        {
            Ok(output) => output,
            Err(CommandError::Timeout(secs)) => {
                let _ = tx
                    .send(TerminalLine {
                        kind: LineKind::System,
                        content: format!("Command timed out after {} seconds", secs),
                        timestamp: chrono::Utc::now(),
                    })
                    .await;
                anyhow::bail!("Command timed out after {} seconds", secs);
            }
            Err(e) => return Err(anyhow::anyhow!("{}", e)),
        };

        for line in output.stdout.lines() {
            let _ = tx
                .send(TerminalLine {
                    kind: LineKind::Stdout,
                    content: line.to_string(),
                    timestamp: chrono::Utc::now(),
                })
                .await;
        }
        for line in output.stderr.lines() {
            let _ = tx
                .send(TerminalLine {
                    kind: LineKind::Stderr,
                    content: line.to_string(),
                    timestamp: chrono::Utc::now(),
                })
                .await;
        }
        Ok(output.exit_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn terminal_executor_rejects_shell_and_uses_allowlist() {
        let root = std::env::temp_dir().join(format!("aegis-term-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("temp dir");
        let executor = TerminalExecutor::new(root.clone(), vec!["echo".to_string()]);
        let (tx, mut rx) = mpsc::channel(8);

        let err = executor
            .exec("echo", &["hi;rm"], tx.clone())
            .await
            .expect_err("metacharacters must be rejected");
        assert!(err.to_string().contains("shell operator"));

        let err = executor
            .exec("sudo", &["id"], tx.clone())
            .await
            .expect_err("non-allowlisted program must be rejected");
        assert!(err.to_string().contains("not in the terminal allowlist"));

        let code = executor
            .exec("echo", &["terminal_ok"], tx)
            .await
            .expect("echo should run");
        assert_eq!(code, 0);
        let line = rx.recv().await.expect("stdout line");
        assert!(line.content.contains("terminal_ok"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
