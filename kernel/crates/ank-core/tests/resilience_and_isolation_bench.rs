//! Reproducible 1-command benchmark covering:
//! 1. Router v3 429 burst isolation & observable resilience counter throughput.
//! 2. Multi-tenant command/workspace isolation invariants.
//!
//! Run with:
//! `cargo test -p ank-core --test resilience_and_isolation_bench -- --nocapture`

use ank_core::enclave::TenantDB;
use ank_core::executor::command::{validate_argv_for_tenant, NON_MASTER_ALLOWED_PROGRAMS};
use ank_core::router::fair_share::FairShareTracker;
use ank_core::router::health::{FailureClass, KeyHealthMatrix};
use ank_core::router::rate_tracker::ModelUsageTracker;
use ank_core::workspace::config::WorkspaceConfig;
use std::time::Instant;

#[tokio::test]
async fn benchmark_failover_resilience_and_isolation() {
    let health = KeyHealthMatrix::new();
    let tracker = ModelUsageTracker::new();
    let fair_share = FairShareTracker::new(60, 300);

    let total_requests = 50usize;
    let mut key_a_hits = 0usize;
    let mut key_b_hits = 0usize;
    let mut isolated_failures = 0usize;

    let started = Instant::now();
    for i in 0..total_requests {
        // Every 5th request simulates a 429 burst on key-a.
        if i % 5 == 0 {
            let trip_provider = health
                .record_failure(
                    Some("key-a"),
                    "groq",
                    "openai/gpt-oss-120b",
                    FailureClass::AccountRateLimit429 {
                        retry_after_secs: 60,
                    },
                )
                .await;
            assert!(
                !trip_provider,
                "429 on key-a must never trip the provider-wide circuit for healthy sibling keys"
            );
            tracker.record_classified_failure_metric(true);
            tracker.record_failover_rotation();
            isolated_failures += 1;
        }

        let snap = health.snapshot().await;
        let selected_key = if snap.is_key_model_healthy("key-a", "openai/gpt-oss-120b") {
            key_a_hits += 1;
            "key-a"
        } else {
            assert!(
                snap.is_key_model_healthy("key-b", "openai/gpt-oss-120b"),
                "key-b must stay healthy while key-a is cooling down"
            );
            key_b_hits += 1;
            "key-b"
        };

        let allowed = fair_share
            .check_and_record("bench_tenant", false, false)
            .await;
        assert!(
            allowed.is_ok(),
            "fair-share should allow {total_requests} requests"
        );
        health
            .record_success(Some(selected_key), "openai/gpt-oss-120b")
            .await;
        tracker.record_turn_completed(true);
    }
    let elapsed_us = started.elapsed().as_micros();
    let metrics = tracker.resilience_metrics();

    assert_eq!(metrics.rate_limits_absorbed, isolated_failures as u64);
    assert_eq!(metrics.failover_rotations, isolated_failures as u64);
    assert_eq!(metrics.free_turns_completed, total_requests as u64);
    assert_eq!(metrics.free_share_pct, Some(100.0));
    assert!(key_b_hits > 0, "traffic must fail over to healthy key-b");

    // Multi-tenant isolation assertions
    let blocked_cmds = [
        vec![
            "python3".to_string(),
            "-c".to_string(),
            "print(1)".to_string(),
        ],
        vec!["cat".to_string(), "/etc/passwd".to_string()],
        vec![
            "git".to_string(),
            "-C".to_string(),
            "/etc".to_string(),
            "status".to_string(),
        ],
    ];
    let mut blocked_count = 0usize;
    for argv in &blocked_cmds {
        if validate_argv_for_tenant(argv, NON_MASTER_ALLOWED_PROGRAMS, false).is_err() {
            blocked_count += 1;
        }
    }
    assert_eq!(blocked_count, blocked_cmds.len());

    let tmp = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("failed to create tempdir: {e}"),
    };
    let prev_data = std::env::var_os("AEGIS_DATA_DIR");
    let prev_env = std::env::var_os("AEGIS_PROJECT_ROOT");
    std::env::set_var("AEGIS_DATA_DIR", tmp.path());
    std::env::set_var("AEGIS_PROJECT_ROOT", "/host/secret/repo");
    let db = match TenantDB::open("bench_isolation_tenant", "bench_session_key_hash") {
        Ok(d) => d,
        Err(e) => panic!("failed to open TenantDB: {e}"),
    };
    let cfg = match WorkspaceConfig::load_all_for_tenant(&db, false) {
        Ok(c) => c,
        Err(e) => panic!("failed to load workspace settings: {e}"),
    };
    match prev_data {
        Some(v) => std::env::set_var("AEGIS_DATA_DIR", v),
        None => std::env::remove_var("AEGIS_DATA_DIR"),
    }
    match prev_env {
        Some(v) => std::env::set_var("AEGIS_PROJECT_ROOT", v),
        None => std::env::remove_var("AEGIS_PROJECT_ROOT"),
    }
    assert!(
        cfg.project_root.is_none(),
        "non-master tenant must never inherit host AEGIS_PROJECT_ROOT"
    );

    println!("\n| Metric | Value |");
    println!("| :--- | ---: |");
    println!("| Total simulated requests | {total_requests} |");
    println!(
        "| 429s isolated & absorbed | {} |",
        metrics.rate_limits_absorbed
    );
    println!("| Failover rotations | {} |", metrics.failover_rotations);
    println!("| Routed to key-a / key-b | {key_a_hits} / {key_b_hits} |");
    println!("| Total decision time | {elapsed_us} us |");
    println!(
        "| Avg time per decision | {:.1} us |",
        elapsed_us as f64 / total_requests as f64
    );
    println!(
        "| Free/local share | {:.1}% |",
        metrics.free_share_pct.unwrap_or(0.0)
    );
    println!(
        "| Isolation checks blocked | {}/{} commands + host env blocked |",
        blocked_count,
        blocked_cmds.len()
    );
}
