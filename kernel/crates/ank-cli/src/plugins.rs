use anyhow::{anyhow, Context, Result};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

pub(crate) fn write_keypair_files(
    secret_path: &Path,
    public_path: &Path,
    secret_hex: &str,
    public_hex: &str,
    force: bool,
) -> Result<()> {
    if !force && (secret_path.exists() || public_path.exists()) {
        return Err(anyhow!(
            "Key file already exists ({} or {}). Pass --force to overwrite.",
            secret_path.display(),
            public_path.display()
        ));
    }

    let mut sec_opts = OpenOptions::new();
    sec_opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        sec_opts.mode(0o600);
    }

    let mut sec_file = sec_opts
        .open(secret_path)
        .with_context(|| format!("Failed to write private key to {}", secret_path.display()))?;
    sec_file.write_all(secret_hex.as_bytes()).with_context(|| {
        format!(
            "Failed to write private key bytes to {}",
            secret_path.display()
        )
    })?;

    std::fs::write(public_path, public_hex)
        .with_context(|| format!("Failed to write public key to {}", public_path.display()))?;

    Ok(())
}
