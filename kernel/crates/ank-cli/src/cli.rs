use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(version, about = "Aegis OS Admin CLI", long_about = None)]
pub(crate) struct Cli {
    #[arg(short, long, global = true, env = "AEGIS_TENANT_ID")]
    pub(crate) tenant: Option<String>,

    #[arg(short, long, global = true, env = "AEGIS_SESSION_KEY")]
    pub(crate) key: Option<String>,

    #[arg(short, long, global = true, default_value = "http://localhost:50051")]
    pub(crate) server: String,

    #[command(subcommand)]
    pub(crate) command: Commands,
}

#[derive(Subcommand, Debug)]
pub(crate) enum Commands {
    /// Renderiza el estado del servicio + health check HTTP
    Status,
    /// Inicia el servicio AegisOS
    Start,
    /// Detiene el servicio AegisOS
    Stop,
    /// Reinicia el servicio AegisOS
    Restart,
    /// Muestra las últimas líneas del log con opción de follow
    Logs {
        /// Número de líneas a mostrar (default: 50)
        #[arg(default_value = "50")]
        lines: usize,
        /// Mantener el stream de logs activo (follow)
        #[arg(short, long)]
        follow: bool,
    },
    /// Imprime la URL con el setup token de primer arranque
    Token,
    /// Muestra la versión del cliente y del servidor
    Version,
    /// Diagnóstico completo de telemetría y SRE
    Diag,
    /// Actualiza Aegis OS al último release
    Update {
        /// Actualizar a la versión de desarrollo (nightly)
        #[arg(long)]
        beta: bool,
        /// Actualizar a la versión estable
        #[arg(long)]
        stable: bool,
    },
    /// Genera un par de claves Ed25519 para firmar plugins Wasm
    Keygen {
        /// Ruta donde guardar la clave privada (.key)
        #[arg(long, default_value = "plugin_signer.key")]
        secret: String,
        /// Ruta donde guardar la clave pública (.pub)
        #[arg(long, default_value = "plugin_signer.pub")]
        public: String,
        /// Sobrescribir archivos de claves existentes
        #[arg(long)]
        force: bool,
    },
    /// Firma un plugin WASM usando una clave privada
    Sign {
        /// Ruta al archivo del plugin WASM
        plugin: String,
        /// Ruta a la clave privada (.key)
        #[arg(long, default_value = "plugin_signer.key")]
        secret: String,
    },
    /// Adapter JSON-RPC 2.0 sobre stdio para editores e IDEs (usa /v1)
    StdioRpc {
        /// URL base de Aegis (default: http://127.0.0.1:8000)
        #[arg(long, env = "AEGIS_BASE_URL")]
        base_url: Option<String>,
        /// Virtual key sk-aegis-... (solo inferencia)
        #[arg(long, env = "AEGIS_VIRTUAL_KEY")]
        virtual_key: Option<String>,
    },

    // ── comandos gRPC legados para retrocompatibilidad ───────────────────────
    /// Renderiza la telemetría del sistema (gRPC)
    GrpcStatus,
    /// Lista los procesos activos en el Kernel
    Ps,
    /// Envía un prompt a la IA y hace streaming de la salida
    Run { prompt: String },
    /// Comandos avanzados de administración (Requiere Master Admin)
    Admin {
        #[command(subcommand)]
        admin_command: AdminCommands,
    },
}

#[derive(Subcommand, Debug)]
pub(crate) enum AdminCommands {
    /// Crea un nuevo Tenant / Enclave
    CreateTenant { name: String },
}
