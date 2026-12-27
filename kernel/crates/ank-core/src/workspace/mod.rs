pub mod config;
pub mod scout;
pub use config::{MergeMode, WorkspaceConfig, WorkspaceSettings};
pub use scout::{FollowupSuggestion, ProjectScout, ProjectScoutReport, ScoutOption};
