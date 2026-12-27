use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_PLAYBOOK_RULES: usize = 40;
pub const MAX_BACKLOG_TASKS: usize = 100;
pub const MAX_MORNING_BRIEFINGS: usize = 30;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum BacklogPriority {
    Critical,
    High,
    Medium,
    Low,
}

impl BacklogPriority {
    pub fn rank(self) -> u8 {
        match self {
            Self::Critical => 0,
            Self::High => 1,
            Self::Medium => 2,
            Self::Low => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BacklogStatus {
    Proposed,
    QueuedForNight,
    InProgress,
    Completed,
    Blocked,
    NeedsHumanReview,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BacklogSource {
    UserRequested,
    ProjectScout,
    NightlyAuditor,
    CiAutoFix,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacklogTask {
    pub id: Uuid,
    pub title: String,
    pub scope: String,
    pub category: String,
    pub priority: BacklogPriority,
    pub status: BacklogStatus,
    pub source: BacklogSource,
    #[serde(default)]
    pub approved_by_user: bool,
    #[serde(default)]
    pub owned_files: Vec<String>,
    #[serde(default)]
    pub done_check: Option<String>,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub pr_url: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl BacklogTask {
    pub fn new(
        title: String,
        scope: String,
        category: String,
        priority: BacklogPriority,
        status: BacklogStatus,
        source: BacklogSource,
        approved_by_user: bool,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            title,
            scope,
            category,
            priority,
            status,
            source,
            approved_by_user,
            owned_files: Vec::new(),
            done_check: None,
            attempts: 0,
            pr_url: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybookRule {
    pub id: Uuid,
    pub category: String,
    pub rule: String,
    pub learned_from: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NightShiftConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_start_hour")]
    pub start_hour_local: u8,
    #[serde(default = "default_end_hour")]
    pub end_hour_local: u8,
    #[serde(default = "default_max_missions")]
    pub max_missions_per_night: u32,
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes_trigger: u64,
    #[serde(default = "default_true")]
    pub auto_discover: bool,
    #[serde(default)]
    pub continuous_24_7: bool,
    #[serde(default = "default_cadence_minutes")]
    pub cadence_minutes: u32,
    #[serde(default = "default_verification_branch")]
    pub verification_branch: String,
    #[serde(default = "default_true")]
    pub push_to_verification_branch: bool,
}

fn default_true() -> bool {
    true
}
fn default_start_hour() -> u8 {
    1
}
fn default_end_hour() -> u8 {
    7
}
fn default_max_missions() -> u32 {
    3
}
fn default_idle_minutes() -> u64 {
    30
}
fn default_cadence_minutes() -> u32 {
    45
}
fn default_verification_branch() -> String {
    "aegis/autodev".to_string()
}

impl Default for NightShiftConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            start_hour_local: 1,
            end_hour_local: 7,
            max_missions_per_night: 3,
            idle_minutes_trigger: 30,
            auto_discover: true,
            continuous_24_7: false,
            cadence_minutes: 45,
            verification_branch: "aegis/autodev".to_string(),
            push_to_verification_branch: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MorningBriefing {
    pub id: Uuid,
    pub date: String,
    pub project_id: String,
    #[serde(default)]
    pub completed_tasks: Vec<String>,
    #[serde(default)]
    pub opened_prs: Vec<String>,
    #[serde(default)]
    pub blocked_tasks: Vec<String>,
    #[serde(default)]
    pub discovered_proposals: Vec<String>,
    #[serde(default)]
    pub delivered: bool,
    pub created_at: DateTime<Utc>,
}

/// Persistent progress record for a project.
/// Survives supervisor lifecycle restarts.
/// Disk path: `users/{tenant}/projects/{project_id}/project.json`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectLedger {
    pub project_id: String,
    pub display_name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Free-text entries synthesized by the LLM when reading project history.
    pub entries: Vec<LedgerEntry>,
    /// User <-> supervisor exchanges.
    pub user_exchanges: Vec<UserExchange>,
    /// Structured engineering backlog (v2, backwards-compatible with v1 JSON).
    #[serde(default)]
    pub backlog: Vec<BacklogTask>,
    /// Evolutionary rules learned from build/test/review corrections on this repo.
    #[serde(default)]
    pub playbook_rules: Vec<PlaybookRule>,
    /// Night Shift governance settings for this project.
    #[serde(default)]
    pub night_shift_config: NightShiftConfig,
    /// Generated Morning Briefings summarizing overnight work.
    #[serde(default)]
    pub morning_briefings: Vec<MorningBriefing>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: Uuid,
    pub content: String,
    pub author: String,
    pub source_agent_role: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserExchange {
    pub id: Uuid,
    pub question: String,
    pub answer: Option<String>,
    pub context: Option<String>,
    pub agent_role: String,
    pub asked_at: DateTime<Utc>,
    pub answered_at: Option<DateTime<Utc>>,
}

impl ProjectLedger {
    pub fn new(project_id: String, display_name: String) -> Self {
        let now = Utc::now();
        Self {
            project_id,
            display_name,
            created_at: now,
            updated_at: now,
            entries: Vec::new(),
            user_exchanges: Vec::new(),
            backlog: Vec::new(),
            playbook_rules: Vec::new(),
            night_shift_config: NightShiftConfig::default(),
            morning_briefings: Vec::new(),
        }
    }

    pub fn add_entry(&mut self, content: String, author: String, source_agent_role: String) {
        self.entries.push(LedgerEntry {
            id: Uuid::new_v4(),
            content,
            author,
            source_agent_role,
            timestamp: Utc::now(),
        });
        self.updated_at = Utc::now();
    }

    /// Inserts a learned rule if not already present (case-insensitive normalized match).
    /// Caps `playbook_rules` at `MAX_PLAYBOOK_RULES`, dropping oldest entries when full.
    pub fn upsert_playbook_rule(&mut self, category: &str, rule: &str, learned_from: &str) -> bool {
        let clean_rule = rule.trim();
        if clean_rule.is_empty() {
            return false;
        }
        let norm = normalize_text(clean_rule);
        if self
            .playbook_rules
            .iter()
            .any(|existing| normalize_text(&existing.rule) == norm)
        {
            return false;
        }
        if self.playbook_rules.len() >= MAX_PLAYBOOK_RULES {
            self.playbook_rules.remove(0);
        }
        self.playbook_rules.push(PlaybookRule {
            id: Uuid::new_v4(),
            category: category.trim().to_string(),
            rule: clean_rule.chars().take(280).collect(),
            learned_from: learned_from.trim().chars().take(120).collect(),
            created_at: Utc::now(),
        });
        self.updated_at = Utc::now();
        true
    }

    /// Adds a backlog task, deduplicating against active tasks with >= 65% keyword overlap.
    pub fn enqueue_backlog_task(&mut self, task: BacklogTask) -> Uuid {
        if let Some(existing) = self.backlog.iter_mut().find(|t| {
            matches!(
                t.status,
                BacklogStatus::Proposed | BacklogStatus::QueuedForNight | BacklogStatus::InProgress
            ) && (text_overlap_ratio(&t.title, &task.title) >= 0.65
                || (!t.scope.is_empty()
                    && !task.scope.is_empty()
                    && text_overlap_ratio(&t.scope, &task.scope) >= 0.65))
        }) {
            if task.approved_by_user && !existing.approved_by_user {
                existing.approved_by_user = true;
            }
            if task.status == BacklogStatus::QueuedForNight
                && existing.status == BacklogStatus::Proposed
            {
                existing.status = BacklogStatus::QueuedForNight;
            }
            if task.priority.rank() < existing.priority.rank() {
                existing.priority = task.priority;
            }
            existing.updated_at = Utc::now();
            self.updated_at = Utc::now();
            return existing.id;
        }

        if self.backlog.len() >= MAX_BACKLOG_TASKS {
            if let Some(pos) = self
                .backlog
                .iter()
                .position(|t| matches!(t.status, BacklogStatus::Completed | BacklogStatus::Blocked))
            {
                self.backlog.remove(pos);
            } else {
                self.backlog.remove(0);
            }
        }
        let id = task.id;
        self.backlog.push(task);
        self.updated_at = Utc::now();
        id
    }

    /// Picks the highest-priority `QueuedForNight` task and transitions it to `InProgress`.
    pub fn next_night_shift_task(&mut self) -> Option<BacklogTask> {
        let idx = self
            .backlog
            .iter()
            .enumerate()
            .filter(|(_, t)| t.status == BacklogStatus::QueuedForNight)
            .min_by_key(|(_, t)| (t.priority.rank(), t.created_at))
            .map(|(i, _)| i)?;

        let task = &mut self.backlog[idx];
        task.status = BacklogStatus::InProgress;
        task.attempts += 1;
        task.updated_at = Utc::now();
        self.updated_at = Utc::now();
        Some(task.clone())
    }

    pub fn complete_backlog_task(&mut self, id: Uuid, pr_url: Option<String>) {
        if let Some(task) = self.backlog.iter_mut().find(|t| t.id == id) {
            task.status = BacklogStatus::Completed;
            if pr_url.is_some() {
                task.pr_url = pr_url;
            }
            task.last_error = None;
            task.updated_at = Utc::now();
            self.updated_at = Utc::now();
        }
    }

    pub fn fail_backlog_task(&mut self, id: Uuid, err: String, max_attempts: u32) {
        if let Some(task) = self.backlog.iter_mut().find(|t| t.id == id) {
            task.last_error = Some(err.chars().take(600).collect());
            task.status = if task.attempts >= max_attempts {
                BacklogStatus::NeedsHumanReview
            } else {
                BacklogStatus::QueuedForNight
            };
            task.updated_at = Utc::now();
            self.updated_at = Utc::now();
        }
    }

    pub fn record_morning_briefing(&mut self, briefing: MorningBriefing) {
        if let Some(existing) = self
            .morning_briefings
            .iter_mut()
            .find(|b| b.date == briefing.date && b.project_id == briefing.project_id)
        {
            for item in briefing.completed_tasks {
                if !existing.completed_tasks.contains(&item) {
                    existing.completed_tasks.push(item);
                }
            }
            for item in briefing.opened_prs {
                if !existing.opened_prs.contains(&item) {
                    existing.opened_prs.push(item);
                }
            }
            for item in briefing.blocked_tasks {
                if !existing.blocked_tasks.contains(&item) {
                    existing.blocked_tasks.push(item);
                }
            }
            for item in briefing.discovered_proposals {
                if !existing.discovered_proposals.contains(&item) {
                    existing.discovered_proposals.push(item);
                }
            }
            existing.delivered = existing.delivered && briefing.delivered;
        } else {
            if self.morning_briefings.len() >= MAX_MORNING_BRIEFINGS {
                self.morning_briefings.remove(0);
            }
            self.morning_briefings.push(briefing);
        }
        self.updated_at = Utc::now();
    }

    /// Formats learned playbook rules, active backlog, and recent history for prompts.
    pub fn format_for_prompt(&self) -> String {
        let mut sections: Vec<String> = Vec::new();

        if !self.playbook_rules.is_empty() {
            let lines: Vec<String> = self
                .playbook_rules
                .iter()
                .rev()
                .take(20)
                .map(|r| format!("- [{}] {}", r.category, r.rule))
                .collect();
            sections.push(format!(
                "[PROJECT PLAYBOOK — LEARNED RULES]\n{}",
                lines.join("\n")
            ));
        }

        let active_backlog: Vec<&BacklogTask> = self
            .backlog
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    BacklogStatus::Proposed
                        | BacklogStatus::QueuedForNight
                        | BacklogStatus::InProgress
                        | BacklogStatus::NeedsHumanReview
                )
            })
            .take(10)
            .collect();
        if !active_backlog.is_empty() {
            let lines: Vec<String> = active_backlog
                .iter()
                .map(|t| {
                    let approved = if t.approved_by_user {
                        "approved"
                    } else {
                        "proposal"
                    };
                    format!(
                        "- [{:?} | {:?} | {}] {}",
                        t.priority, t.status, approved, t.title
                    )
                })
                .collect();
            sections.push(format!("[ACTIVE PROJECT BACKLOG]\n{}", lines.join("\n")));
        }

        if !self.entries.is_empty() {
            let skip = self.entries.len().saturating_sub(15);
            let lines: Vec<String> = self.entries[skip..]
                .iter()
                .map(|e| format!("[{}] {}", e.timestamp.format("%Y-%m-%d %H:%M"), e.content))
                .collect();
            sections.push(format!("[RECENT PROJECT HISTORY]\n{}", lines.join("\n")));
        }

        sections.join("\n\n")
    }
}

fn normalize_text(s: &str) -> String {
    s.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn text_overlap_ratio(a: &str, b: &str) -> f64 {
    let norm = |s: &str| {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 3)
            .map(str::to_string)
            .collect::<std::collections::HashSet<String>>()
    };
    let set_a = norm(a);
    let set_b = norm(b);
    let min_len = set_a.len().min(set_b.len());
    if min_len == 0 {
        return if normalize_text(a) == normalize_text(b) && !a.trim().is_empty() {
            1.0
        } else {
            0.0
        };
    }
    let shared = set_a.intersection(&set_b).count();
    shared as f64 / min_len as f64
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn v1_ledger_json_deserializes_with_v2_defaults() {
        let v1_json = r#"{
            "project_id": "aegis-core",
            "display_name": "Aegis Core",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "entries": [],
            "user_exchanges": []
        }"#;
        let ledger: ProjectLedger = serde_json::from_str(v1_json).unwrap();
        assert!(ledger.backlog.is_empty());
        assert!(ledger.playbook_rules.is_empty());
        assert!(ledger.night_shift_config.enabled);
        assert_eq!(ledger.night_shift_config.start_hour_local, 1);
        assert_eq!(ledger.night_shift_config.end_hour_local, 7);
        assert_eq!(ledger.night_shift_config.max_missions_per_night, 3);
    }

    #[test]
    fn playbook_rules_deduplicate_and_cap() {
        let mut ledger = ProjectLedger::new("demo".into(), "Demo".into());
        assert!(ledger.upsert_playbook_rule("ci", "Avoid unwrap in non-test code", "clippy"));
        assert!(!ledger.upsert_playbook_rule("ci", "  avoid   unwrap in non-test code ", "review"));
        assert_eq!(ledger.playbook_rules.len(), 1);

        for i in 0..(MAX_PLAYBOOK_RULES + 5) {
            ledger.upsert_playbook_rule("rust", &format!("Rule number {i}"), "test");
        }
        assert_eq!(ledger.playbook_rules.len(), MAX_PLAYBOOK_RULES);
    }

    #[test]
    fn backlog_deduplicates_and_picks_highest_priority() {
        let mut ledger = ProjectLedger::new("demo".into(), "Demo".into());
        let id1 = ledger.enqueue_backlog_task(BacklogTask::new(
            "Add unit tests for router scoring".into(),
            "Add unit tests covering scoring weights in router".into(),
            "testing".into(),
            BacklogPriority::Medium,
            BacklogStatus::Proposed,
            BacklogSource::ProjectScout,
            false,
        ));
        let id2 = ledger.enqueue_backlog_task(BacklogTask::new(
            "Add unit tests for router scoring".into(),
            "Add unit tests covering scoring weights in router".into(),
            "testing".into(),
            BacklogPriority::High,
            BacklogStatus::QueuedForNight,
            BacklogSource::UserRequested,
            true,
        ));
        assert_eq!(id1, id2);
        assert_eq!(ledger.backlog.len(), 1);
        assert!(ledger.backlog[0].approved_by_user);

        ledger.enqueue_backlog_task(BacklogTask::new(
            "Fix failing clippy lint on bridge".into(),
            "Resolve clippy warnings in git bridge".into(),
            "ci".into(),
            BacklogPriority::Critical,
            BacklogStatus::QueuedForNight,
            BacklogSource::CiAutoFix,
            true,
        ));

        let next = ledger.next_night_shift_task().unwrap();
        assert_eq!(next.priority, BacklogPriority::Critical);
        assert_eq!(next.status, BacklogStatus::InProgress);
        assert_eq!(next.attempts, 1);

        ledger.complete_backlog_task(next.id, Some("https://github.com/org/repo/pull/1".into()));
        let formatted = ledger.format_for_prompt();
        assert!(formatted.contains("[ACTIVE PROJECT BACKLOG]"));
        assert!(formatted.contains("Add unit tests for router scoring"));
    }
}
