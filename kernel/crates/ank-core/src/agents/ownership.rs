use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipConflict {
    pub path: String,
    pub owner: String,
    pub requester: String,
}

#[derive(Debug, Default)]
pub struct FileOwnershipRegistry {
    owners: Mutex<HashMap<String, String>>,
}

impl FileOwnershipRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn claim(&self, agent: &str, path: &str) -> Result<(), OwnershipConflict> {
        let mut guard = self.lock();
        let normalized = normalize_path(path);
        if let Some(owner) = guard.get(&normalized) {
            if owner != agent {
                return Err(OwnershipConflict {
                    path: normalized,
                    owner: owner.clone(),
                    requester: agent.to_string(),
                });
            }
        } else {
            guard.insert(normalized, agent.to_string());
        }
        Ok(())
    }

    pub fn release(&self, agent: &str, path: &str) {
        let mut guard = self.lock();
        let normalized = normalize_path(path);
        if guard.get(&normalized).map(|o| o == agent).unwrap_or(false) {
            guard.remove(&normalized);
        }
    }

    pub fn release_all(&self, agent: &str) {
        let mut guard = self.lock();
        guard.retain(|_, owner| owner != agent);
    }

    pub fn owner(&self, path: &str) -> Option<String> {
        self.lock().get(&normalize_path(path)).cloned()
    }

    pub fn conflicts(&self, agent: &str, paths: &[&str]) -> Vec<OwnershipConflict> {
        let mut out = Vec::new();
        for path in paths {
            if let Some(owner) = self.owner(path) {
                if owner != agent {
                    out.push(OwnershipConflict {
                        path: normalize_path(path),
                        owner,
                        requester: agent.to_string(),
                    });
                }
            }
        }
        out
    }

    pub fn worktree_path(base: &Path, agent: &str) -> PathBuf {
        base.join("worktrees").join(sanitize_agent(agent))
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.owners.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

fn sanitize_agent(agent: &str) -> String {
    agent
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_and_conflict() {
        let reg = FileOwnershipRegistry::new();
        assert!(reg.claim("a1", "src/main.rs").is_ok());
        let err = reg.claim("a2", "src/main.rs").unwrap_err();
        assert_eq!(err.owner, "a1");
        assert_eq!(err.requester, "a2");
    }

    #[test]
    fn release_allows_reclaim() {
        let reg = FileOwnershipRegistry::new();
        reg.claim("a1", "src/lib.rs").unwrap();
        reg.release("a1", "src/lib.rs");
        assert!(reg.claim("a2", "src/lib.rs").is_ok());
    }

    #[test]
    fn release_all_clears_only_target_agent() {
        let reg = FileOwnershipRegistry::new();
        reg.claim("a1", "src/a.rs").unwrap();
        reg.claim("a1", "src/b.rs").unwrap();
        reg.claim("a2", "src/c.rs").unwrap();
        reg.release_all("a1");
        assert!(reg.owner("src/a.rs").is_none());
        assert!(reg.owner("src/b.rs").is_none());
        assert_eq!(reg.owner("src/c.rs").as_deref(), Some("a2"));
        assert!(reg.claim("a2", "src/a.rs").is_ok());
    }

    #[test]
    fn worktree_path_isolated() {
        let p = FileOwnershipRegistry::worktree_path(std::path::Path::new("/tmp/repo"), "agent 1");
        assert!(p.ends_with("worktrees/agent_1"));
    }
}
