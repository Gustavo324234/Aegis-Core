use ank_core::chronos::night_shift::resolve_project_root_for_tenant;
use ank_core::enclave::TenantDB;
use ank_core::executor::command::{
    parse_command_line, validate_argv_for_tenant, CommandError, DEFAULT_ALLOWED_PROGRAMS,
    NON_MASTER_ALLOWED_PROGRAMS,
};
use ank_core::pcb::PCB;
use ank_core::workspace::config::WorkspaceConfig;

#[test]
fn non_master_command_policy_blocks_interpreters_and_absolute_paths() {
    let cases = [
        ("cat /etc/aegis/aegis.env", true),
        ("python3 -c print(1)", true),
        ("python script.py", true),
        ("node -e console.log(1)", true),
        ("git status", true),
        ("ls /etc", true),
        ("ls /var/lib/aegis", true),
        ("echo ~/secret", true),
        ("ls C:\\Windows\\System32", true),
        ("ls ../other_tenant", true),
        ("ls .", false),
        ("pwd", false),
        ("echo hello", false),
    ];

    for (cmd, should_fail) in cases {
        let argv = parse_command_line(cmd).expect("valid tokenization");
        let res = validate_argv_for_tenant(&argv, NON_MASTER_ALLOWED_PROGRAMS, false);
        assert_eq!(
            res.is_err(),
            should_fail,
            "cmd={cmd:?} expected fail={should_fail}, got {res:?}"
        );
    }

    // Even if a caller checks against the broader list, absolute paths must still be blocked for !is_master.
    let abs_argv = parse_command_line("ls /etc/passwd").expect("valid tokenization");
    assert_eq!(
        validate_argv_for_tenant(&abs_argv, DEFAULT_ALLOWED_PROGRAMS, false),
        Err(CommandError::AbsolutePathNotAllowed)
    );
}

#[test]
fn non_master_workspace_config_ignores_host_env_and_cwd_fallbacks() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prev_data = std::env::var_os("AEGIS_DATA_DIR");
    let prev_proj = std::env::var_os("AEGIS_PROJECT_ROOT");
    let prev_gh = std::env::var_os("GITHUB_TOKEN");

    std::env::set_var("AEGIS_DATA_DIR", tmp.path());
    std::env::set_var("AEGIS_PROJECT_ROOT", tmp.path());
    std::env::set_var("GITHUB_TOKEN", "ghp_host_secret_should_not_leak");

    let tenant_id = "isolation_test_tenant_a";
    let session_key = "test_session_key_hash_isolation_a";
    let db = TenantDB::open(tenant_id, session_key).expect("open tenant db");

    let settings = WorkspaceConfig::load_all_for_tenant(&db, false).expect("load settings");
    assert!(
        settings.project_root.is_none(),
        "non-master must not inherit AEGIS_PROJECT_ROOT or current_dir(), got {:?}",
        settings.project_root
    );
    assert!(
        settings.github_token.is_none(),
        "non-master must not inherit host GITHUB_TOKEN"
    );

    // Default fail-closed `load_all` must behave identically.
    let default_settings = WorkspaceConfig::load_all(&db).expect("load default settings");
    assert!(default_settings.project_root.is_none());
    assert!(default_settings.github_token.is_none());

    // resolve_project_root_for_tenant must never return host repo/cwd for non-master.
    let resolved = resolve_project_root_for_tenant(tenant_id, session_key, false);
    assert!(
        resolved.is_none(),
        "non-master without isolated workspace dir must get None, got {resolved:?}"
    );

    // PCB defaults fail-closed to non-master.
    let pcb = PCB::new("test".to_string(), 5, "hello".to_string());
    assert!(!pcb.is_master, "PCB::new must default is_master to false");

    // Restore env vars cleanly.
    match prev_data {
        Some(v) => std::env::set_var("AEGIS_DATA_DIR", v),
        None => std::env::remove_var("AEGIS_DATA_DIR"),
    }
    match prev_proj {
        Some(v) => std::env::set_var("AEGIS_PROJECT_ROOT", v),
        None => std::env::remove_var("AEGIS_PROJECT_ROOT"),
    }
    match prev_gh {
        Some(v) => std::env::set_var("GITHUB_TOKEN", v),
        None => std::env::remove_var("GITHUB_TOKEN"),
    }
}
