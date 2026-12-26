use crate::agents::tool_registry::{ToolDefinition, ToolRegistry};
use serde_json::json;

impl ToolRegistry {
    pub(crate) fn read_file() -> ToolDefinition {
        ToolDefinition {
            name: "read_file",
            description: "Read the contents of a file. Path is relative to your workspace unless an absolute path was explicitly approved by the user.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "File path. Relative paths resolve inside the tenant workspace."
                    },
                    "offset": {
                        "type": "integer",
                        "description": "Optional: start reading from this line (0-based). Useful for large files."
                    },
                    "length": {
                        "type": "integer",
                        "description": "Optional: max number of lines to read. Default: 200."
                    }
                },
                "required": ["path"]
            }),
        }
    }

    pub(crate) fn write_file() -> ToolDefinition {
        ToolDefinition {
            name: "write_file",
            description: "Write or overwrite a file. Creates parent directories if needed. Path must be inside the workspace.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "File path relative to workspace."
                    },
                    "content": {
                        "type": "string",
                        "description": "Full content to write."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["rewrite", "append"],
                        "description": "rewrite (default) replaces the file. append adds to the end."
                    }
                },
                "required": ["path", "content"]
            }),
        }
    }

    pub(crate) fn list_files() -> ToolDefinition {
        ToolDefinition {
            name: "list_files",
            description: "List files and directories at a path. Defaults to workspace root.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Directory path. Defaults to workspace root if omitted."
                    },
                    "depth": {
                        "type": "integer",
                        "description": "Max recursion depth. Default: 2. Max: 4."
                    }
                },
                "required": []
            }),
        }
    }

    // --- CORE-273: ProjectLedger tool ---

    pub(crate) fn approve_path() -> ToolDefinition {
        ToolDefinition {
            name: "approve_path",
            description: "Approve an external path for filesystem access by specialists. Only call this after the user has explicitly authorized access to that path via ask_user.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute path to approve."
                    }
                },
                "required": ["path"]
            }),
        }
    }

    // --- CORE-272: Project ledger read for ChatAgent ---

    pub(crate) fn get_project_ledger() -> ToolDefinition {
        ToolDefinition {
            name: "get_project_ledger",
            description: "Get the history of a project: entries recorded by supervisors and exchanges with the user. Use ONLY when the user explicitly asks about a project's progress, decisions, or what was discussed with supervisors. Do not use proactively.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "project_name": {
                        "type": "string",
                        "description": "Name of the project to query."
                    }
                },
                "required": ["project_name"]
            }),
        }
    }

    // --- CORE-289: Agent status for ChatAgent ---

    pub(crate) fn get_agent_status() -> ToolDefinition {
        ToolDefinition {
            name: "get_agent_status",
            description: "Get the current status of all agents working on a project. \
                          Use this before spawning a new supervisor to check if one \
                          already exists. Use when the user asks about project progress.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "project_name": {
                        "type": "string",
                        "description": "Name of the project to check. Leave empty to get all active projects."
                    }
                },
                "required": []
            }),
        }
    }

    // --- CORE-FIX: shell verification for specialists ---

    pub(crate) fn execute_command() -> ToolDefinition {
        ToolDefinition {
            name: "execute_command",
            description: "Run a command for VERIFICATION (build, test, lint, status checks). \
                          Commands run without a shell (argv only); shell chaining/redirection \
                          operators (;, &&, ||, |, >, <, $, backticks, newlines) are rejected. \
                          Only whitelisted programs are allowed: cargo, rustc, npm, pnpm, yarn, \
                          git, python, python3, pytest, node, deno, bun, go, gradle, mvn, make, \
                          ls, echo, pwd, cat, head, tail, protoc. \
                          Default timeout 300s (configurable with AEGIS_COMMAND_TIMEOUT). \
                          Output is truncated to 8KB per stream (stdout/stderr). \
                          Aegis does not auto-install packages; install missing tools manually \
                          and use this tool only to verify your work inside the workspace.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": {
                        "type": "string",
                        "description": "Full command line, e.g. 'cargo check -p my-crate' or 'git status'."
                    },
                    "cwd": {
                        "type": "string",
                        "description": "Working directory relative to the workspace. Defaults to workspace root."
                    }
                },
                "required": ["command"]
            }),
        }
    }

    pub(crate) fn manage_workspace() -> ToolDefinition {
        ToolDefinition {
            name: "manage_workspace",
            description: "Get or switch the active local project folder (project_root) directly from chat. Automatically detects the GitHub owner/repo from .git/config when switching folders.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["get", "set"],
                        "description": "'get' returns the active/auto-detected workspace; 'set' switches to project_root."
                    },
                    "project_root": {
                        "type": "string",
                        "description": "Local directory path to work in (required for action='set')."
                    },
                    "github_repo": {
                        "type": "string",
                        "description": "Optional owner/repo override (auto-detected from .git/config if omitted)."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    pub(crate) fn scout_project() -> ToolDefinition {
        ToolDefinition {
            name: "scout_project",
            description: "Proactively inspect the active project repository, propose concrete engineering options with interactive cards, manage the structured overnight backlog, configure Night Shift hours, or record learned Playbook rules.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["scan", "backlog_list", "backlog_add", "queue_night", "configure_night_shift", "add_playbook_rule"],
                        "description": "Action to perform on the active project."
                    },
                    "title": { "type": "string", "description": "Short task title for backlog_add / queue_night." },
                    "scope": { "type": "string", "description": "Detailed execution prompt for backlog_add / queue_night." },
                    "category": { "type": "string", "description": "Category (testing, ci, quality, docs, refactor)." },
                    "priority": { "type": "string", "enum": ["critical", "high", "medium", "low"] },
                    "rule": { "type": "string", "description": "Lesson or convention for add_playbook_rule." },
                    "enabled": { "type": "boolean", "description": "Enable/disable Night Shift." },
                    "start_hour_local": { "type": "integer", "description": "Local start hour (0-23)." },
                    "end_hour_local": { "type": "integer", "description": "Local end hour (0-23)." },
                    "max_missions_per_night": { "type": "integer", "description": "Max autonomous missions per night." },
                    "auto_discover": { "type": "boolean", "description": "Whether Night Shift may discover safe maintenance PRs autonomously." }
                },
                "required": ["action"]
            }),
        }
    }

    pub(crate) fn manage_git_pr() -> ToolDefinition {
        ToolDefinition {
            name: "manage_git_pr",
            description: "Run safe Git and GitHub Pull Request operations on the configured project_root repository using Aegis's bot identity and GitHub token. Never commits or pushes directly to main/master.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["status", "diff_stat", "create_branch", "commit", "push", "create_pr", "pr_checks"],
                        "description": "Git/PR action to execute."
                    },
                    "branch_name": {
                        "type": "string",
                        "description": "Feature branch name (for create_branch, push, or create_pr head)."
                    },
                    "base_branch": {
                        "type": "string",
                        "description": "Base branch (default: 'main', for create_branch or create_pr)."
                    },
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Files to stage on commit. Omit or pass [] to stage all changes."
                    },
                    "message": {
                        "type": "string",
                        "description": "Commit message (Conventional Commits in English)."
                    },
                    "title": {
                        "type": "string",
                        "description": "Pull request title in English (for create_pr)."
                    },
                    "body": {
                        "type": "string",
                        "description": "Pull request Markdown description with summary and verification (for create_pr)."
                    },
                    "pr_number": {
                        "type": "integer",
                        "description": "Pull request number (for pr_checks)."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    pub(crate) fn manage_users() -> ToolDefinition {
        ToolDefinition {
            name: "manage_users",
            description: "Manage system sub-users and permissions (Owner account only). Can list users, create a sub-user account, reset a sub-user password, update sub-user notes/permissions, or delete a sub-user.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "create", "reset_password", "set_permissions", "delete"],
                        "description": "Action to perform on sub-user accounts."
                    },
                    "username": {
                        "type": "string",
                        "description": "Sub-user username (lowercase ASCII letters, digits, '_' or '-')."
                    },
                    "password": {
                        "type": "string",
                        "description": "Optional password when creating (at least 6 characters; omit for temporary passphrase), or required for reset_password."
                    },
                    "permissions": {
                        "type": "string",
                        "description": "Optional permissions/access scope notes for the sub-user (e.g. 'chat y recordatorios')."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    // --- CORE-277: Web search for specialists ---
}
