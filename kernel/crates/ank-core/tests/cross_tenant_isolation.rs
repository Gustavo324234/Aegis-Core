use ank_core::enclave::TenantDB;
use ank_core::workspace::config::WorkspaceConfig;

#[test]
fn cross_tenant_enclaves_are_strictly_isolated() -> Result<(), Box<dyn std::error::Error>> {
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let tenant_a = format!("iso_alpha_{suffix}");
    let tenant_b = format!("iso_beta_{suffix}");
    let key_a = "alpha_secret_session_key_12345";
    let key_b = "beta_secret_session_key_67890";

    {
        let db_a = TenantDB::open(&tenant_a, key_a)?;
        db_a.add_personal_fact("secret", "Alpha private launch code 999", "test")?;
        db_a.add_reminder("2027-01-15 10:00", "Alpha board meeting")?;
        db_a.add_expense(425.50, "Alpha private invoice", Some("negocio"))?;
        WorkspaceConfig::set(&db_a, "project_root", "/private/alpha/repo")?;
    }

    let db_b = TenantDB::open(&tenant_b, key_b)?;
    let b_facts = db_b.get_personal_facts(50)?;
    let b_reminders = db_b.get_reminders(50)?;
    let b_expenses = db_b.get_expenses(50)?;
    let b_project_root = WorkspaceConfig::get(&db_b, "project_root")?;

    assert!(
        !b_facts
            .iter()
            .any(|v| v.to_string().contains("Alpha private launch code")),
        "tenant B must not read tenant A personal facts"
    );
    assert!(
        !b_reminders
            .iter()
            .any(|v| v.to_string().contains("Alpha board meeting")),
        "tenant B must not read tenant A reminders"
    );
    assert!(
        !b_expenses
            .iter()
            .any(|v| v.to_string().contains("Alpha private invoice")),
        "tenant B must not read tenant A expenses"
    );
    assert_ne!(
        b_project_root.as_deref(),
        Some("/private/alpha/repo"),
        "tenant B must not read tenant A workspace config"
    );

    // Opening tenant A's SQLCipher database with tenant B's key must fail.
    let cross_key_attempt = TenantDB::open(&tenant_a, key_b);
    assert!(
        cross_key_attempt.is_err(),
        "opening tenant A enclave with tenant B key must fail"
    );

    Ok(())
}
