/// Carga las variables de entorno desde un archivo `.env` o la ruta por defecto del sistema.
/// Nota: En entornos NixOS usando la configuración Kiosk o de entrenamiento local,
/// asegúrese de que las variables de entorno requeridas estén correctamente inicializadas.
pub(crate) fn load_env_file() {
    let mut candidates: Vec<std::path::PathBuf> = vec![];

    // 1. Override explícito via variable de entorno
    if let Ok(explicit) = std::env::var("AEGIS_ENV_FILE") {
        candidates.push(std::path::PathBuf::from(explicit));
    }

    // 2. Path por defecto según plataforma
    #[cfg(windows)]
    candidates.push(std::path::PathBuf::from(r"C:\ProgramData\Aegis\aegis.env"));

    #[cfg(not(windows))]
    candidates.push(std::path::PathBuf::from("/etc/aegis/aegis.env"));

    // 3. .env en el directorio de trabajo actual (dev convenience)
    candidates.push(std::path::PathBuf::from(".env"));

    for path in &candidates {
        if path.exists() {
            match dotenvy::from_path_override(path) {
                Ok(_) => return, // tracing no está inicializado aún, no logueamos
                Err(e) => eprintln!("[WARN] Failed to load env file {:?}: {}", path, e),
            }
        }
    }
    // Si no se encontró ningún env file, continuar normalmente.
    // Linux/Docker: las vars vienen del entorno del proceso vía systemd EnvironmentFile=
}

pub(crate) fn resolve_data_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("AEGIS_DATA_DIR") {
        return std::path::PathBuf::from(dir);
    }
    let base = dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    let data_dir = base.join("aegis");
    std::fs::create_dir_all(&data_dir).ok();
    data_dir
}
