use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const HOUR_WINDOW: Duration = Duration::from_secs(3600);
const DAY_WINDOW: Duration = Duration::from_secs(86400);

const DEFAULT_HOURLY_LIMIT: usize = 60;
const DEFAULT_DAILY_LIMIT: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FairShareExceeded {
    pub window: &'static str,
    pub limit: usize,
    pub retry_after_secs: u64,
}

impl std::fmt::Display for FairShareExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Shared server key {} quota reached ({} requests). Retry in {}s or add your own free API key in Settings → Engine.",
            self.window, self.limit, self.retry_after_secs
        )
    }
}

#[derive(Debug)]
struct FairShareState {
    default_hourly: usize,
    default_daily: usize,
    tenant_daily_overrides: HashMap<String, usize>,
    usage: HashMap<String, VecDeque<Instant>>,
}

/// Sliding-window fair-share budget tracker for non-master tenants consuming
/// shared server-wide API keys. Master/owner tenants and tenants using their
/// own BYOK keys are always exempt.
pub struct FairShareTracker {
    state: Mutex<FairShareState>,
}

impl Default for FairShareTracker {
    fn default() -> Self {
        Self::from_env()
    }
}

impl FairShareTracker {
    pub fn from_env() -> Self {
        let hourly = std::env::var("AEGIS_GLOBAL_KEY_HOURLY_LIMIT")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_HOURLY_LIMIT);
        let daily = std::env::var("AEGIS_GLOBAL_KEY_DAILY_LIMIT")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_DAILY_LIMIT);
        Self::new(hourly, daily)
    }

    pub fn new(default_hourly: usize, default_daily: usize) -> Self {
        Self {
            state: Mutex::new(FairShareState {
                default_hourly,
                default_daily,
                tenant_daily_overrides: HashMap::new(),
                usage: HashMap::new(),
            }),
        }
    }

    pub async fn set_tenant_daily_limit(&self, tenant_id: &str, daily_limit: usize) {
        let mut st = self.state.lock().await;
        st.tenant_daily_overrides
            .insert(tenant_id.to_string(), daily_limit);
    }

    pub async fn get_tenant_daily_limit(&self, tenant_id: &str) -> usize {
        let st = self.state.lock().await;
        st.tenant_daily_overrides
            .get(tenant_id)
            .copied()
            .unwrap_or(st.default_daily)
    }

    pub async fn check_and_record(
        &self,
        tenant_id: &str,
        is_master: bool,
        is_tenant_own_key: bool,
    ) -> Result<(), FairShareExceeded> {
        self.check_and_record_at(tenant_id, is_master, is_tenant_own_key, Instant::now())
            .await
    }

    pub async fn check_and_record_at(
        &self,
        tenant_id: &str,
        is_master: bool,
        is_tenant_own_key: bool,
        now: Instant,
    ) -> Result<(), FairShareExceeded> {
        if is_master || is_tenant_own_key {
            return Ok(());
        }

        let mut st = self.state.lock().await;
        let hourly_limit = st.default_hourly;
        let daily_limit = st
            .tenant_daily_overrides
            .get(tenant_id)
            .copied()
            .unwrap_or(st.default_daily);

        if hourly_limit == 0 && daily_limit == 0 {
            return Ok(());
        }

        let bucket = st.usage.entry(tenant_id.to_string()).or_default();
        while let Some(&front) = bucket.front() {
            if now.duration_since(front) >= DAY_WINDOW {
                bucket.pop_front();
            } else {
                break;
            }
        }

        if daily_limit > 0 && bucket.len() >= daily_limit {
            let retry_after_secs = bucket
                .front()
                .map(|oldest| {
                    DAY_WINDOW
                        .saturating_sub(now.duration_since(*oldest))
                        .as_secs()
                        .max(1)
                })
                .unwrap_or(60);
            return Err(FairShareExceeded {
                window: "daily",
                limit: daily_limit,
                retry_after_secs,
            });
        }

        if hourly_limit > 0 {
            let hour_hits: Vec<Instant> = bucket
                .iter()
                .copied()
                .filter(|ts| now.duration_since(*ts) < HOUR_WINDOW)
                .collect();
            if hour_hits.len() >= hourly_limit {
                let retry_after_secs = hour_hits
                    .first()
                    .map(|oldest| {
                        HOUR_WINDOW
                            .saturating_sub(now.duration_since(*oldest))
                            .as_secs()
                            .max(1)
                    })
                    .unwrap_or(60);
                return Err(FairShareExceeded {
                    window: "hourly",
                    limit: hourly_limit,
                    retry_after_secs,
                });
            }
        }

        bucket.push_back(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn exempts_master_and_byok_keys() {
        let tracker = FairShareTracker::new(1, 1);
        let now = Instant::now();
        for _ in 0..5 {
            assert!(tracker
                .check_and_record_at("owner", true, false, now)
                .await
                .is_ok());
            assert!(tracker
                .check_and_record_at("alice", false, true, now)
                .await
                .is_ok());
        }
    }

    #[tokio::test]
    async fn enforces_hourly_and_daily_limits_with_window_expiry() {
        let tracker = FairShareTracker::new(2, 3);
        let t0 = Instant::now();

        assert!(tracker
            .check_and_record_at("bob", false, false, t0)
            .await
            .is_ok());
        assert!(tracker
            .check_and_record_at("bob", false, false, t0)
            .await
            .is_ok());
        let err = tracker
            .check_and_record_at("bob", false, false, t0)
            .await
            .expect_err("3rd hit inside 1h must trip hourly limit");
        assert_eq!(err.window, "hourly");

        let t1 = t0 + Duration::from_secs(3601);
        assert!(tracker
            .check_and_record_at("bob", false, false, t1)
            .await
            .is_ok());
        let err_daily = tracker
            .check_and_record_at("bob", false, false, t1)
            .await
            .expect_err("4th hit inside 24h must trip daily limit");
        assert_eq!(err_daily.window, "daily");

        let t2 = t0 + DAY_WINDOW + Duration::from_secs(1);
        assert!(tracker
            .check_and_record_at("bob", false, false, t2)
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn applies_per_tenant_daily_override() {
        let tracker = FairShareTracker::new(100, 100);
        tracker.set_tenant_daily_limit("invitee", 2).await;
        let now = Instant::now();

        assert!(tracker
            .check_and_record_at("invitee", false, false, now)
            .await
            .is_ok());
        assert!(tracker
            .check_and_record_at("invitee", false, false, now)
            .await
            .is_ok());
        let err = tracker
            .check_and_record_at("invitee", false, false, now)
            .await
            .expect_err("override daily limit of 2 must block 3rd hit");
        assert_eq!(err.limit, 2);
        assert_eq!(err.window, "daily");
    }
}
