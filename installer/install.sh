#!/usr/bin/env bash
# ==============================================================================
# AEGIS OS — UNIFIED INSTALLER (SRE GRADE)
# ==============================================================================
# OS: Ubuntu / Debian
# Tickets: CORE-040, CORE-122
# ==============================================================================

set -euo pipefail

# --- Configuration ---
CONFIG_DIR="/etc/aegis"
BIN_DIR="/usr/local/bin"
DATA_DIR="/var/lib/aegis"
UI_DIST_PATH="/usr/share/aegis/ui"
ENV_FILE="$CONFIG_DIR/aegis.env"
LOG_FILE="/root/aegis_install.log"
INSTALL_ROOT="/opt/aegis"

GITHUB_ORG="Gustavo324234"
GITHUB_REPO="Aegis-Core"
# CORE-457: there is no literal `latest` release tag in this repo. Empty means
# "auto-resolve the newest stable `v*` release (fallback: nightly)". Overridden
# by --tag <tag>, --nightly or --stable below.
RELEASE_TAG=""
RELEASE_TAG_EXPLICIT=""

RED='\033[0;31m'
GREEN='\033[0;32m'
CYAN='\033[0;36m'
YELLOW='\033[1;33m'
NC='\033[0m'

INSTALL_MODE="1"
ARCH="x86_64"
INFERENCE_PROFILE="cloud"
SETUP_HTTPS="false"
AEGIS_DOMAIN=""
AEGIS_EMAIL=""
AI_PROVIDER="none"
AI_API_KEY=""
AI_MODEL=""
AEGIS_HTTP_PORT="8000"
ADVANCED_INSTALL="${AEGIS_ADVANCED_INSTALL:-false}"
DRY_RUN="false"
USER_INSTALL="false"
OS_TYPE="linux"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --advanced|-a) ADVANCED_INSTALL="true"; shift ;;
        --docker)      INSTALL_MODE="2"; shift ;;
        --dry-run)     DRY_RUN="true"; shift ;;
        --user)        USER_INSTALL="true"; shift ;;
        --nightly)     RELEASE_TAG_EXPLICIT="nightly"; shift ;;
        --stable)      RELEASE_TAG_EXPLICIT=""; shift ;;
        --tag)         RELEASE_TAG_EXPLICIT="${2:-}"; shift; [[ $# -gt 0 ]] && shift ;;
        --tag=*)       RELEASE_TAG_EXPLICIT="${1#*=}"; shift ;;
        *)             shift ;;
    esac
done

detect_os() {
    case "$(uname -s)" in
        Darwin)
            OS_TYPE="macos"
            USER_INSTALL="true"
            ;;
        Linux)
            OS_TYPE="linux"
            if [[ "$EUID" -ne 0 && "$USER_INSTALL" != "true" ]]; then
                USER_INSTALL="true"
                echo -e "${CYAN}  ->${NC} Non-root user detected on Linux — switching to local user-mode install (~/.local/bin)."
                echo -e "${CYAN}  ->${NC} For a systemd server daemon on Ubuntu/Debian, re-run with: sudo bash install.sh"
            fi
            ;;
        *)
            echo -e "${RED}[ERROR]${NC} Unsupported OS: $(uname -s). Use installer/install.ps1 on Windows." >&2
            exit 1
            ;;
    esac
}

log()     { [[ -n "${LOG_FILE:-}" ]] && touch "$LOG_FILE" 2>/dev/null && echo "[INFO] $(date '+%H:%M:%S') - $1" >> "$LOG_FILE" || true; echo -e "${CYAN}  ->${NC} $1"; }
success() { [[ -n "${LOG_FILE:-}" ]] && touch "$LOG_FILE" 2>/dev/null && echo "[OK]   $(date '+%H:%M:%S') - $1" >> "$LOG_FILE" || true; echo -e "${GREEN}  [OK]${NC} $1"; }
warn()    { [[ -n "${LOG_FILE:-}" ]] && touch "$LOG_FILE" 2>/dev/null && echo "[WARN] $(date '+%H:%M:%S') - $1" >> "$LOG_FILE" || true; echo -e "${YELLOW}  [!]${NC} $1"; }
error()   { [[ -n "${LOG_FILE:-}" ]] && touch "$LOG_FILE" 2>/dev/null && echo "[ERROR] $(date '+%H:%M:%S') - $1" >> "$LOG_FILE" || true; echo -e "${RED}[ERROR]${NC} $1" >&2; exit 1; }

# CORE-457 — resolve which GitHub release actually ships the installer assets.
#
# There is no release tagged `latest`. GitHub's `releases/latest/download/...`
# alias exists but resolves to whatever release was marked "latest", which in
# this monorepo gets polluted by per-crate release-please tags
# (`shell-ui-vX.Y.Z`, `ank-server-vX.Y.Z`) that carry NO OS binaries. Only
# product `v*` tags (and the `nightly` prerelease) carry them.
#
# Strategy: prefer the newest non-prerelease `v*` tag from the API; fall back
# to `nightly` if the API is unreachable/rate-limited or no product tag exists.
# An explicit --tag/--nightly wins over auto-resolution.
resolve_release_candidates() {
    if [[ -n "${RELEASE_TAG_EXPLICIT:-}" ]]; then
        printf '%s\n' "$RELEASE_TAG_EXPLICIT"
        return
    fi

    local api_json=""
    api_json=$(curl -s --max-time 15 \
        "https://api.github.com/repos/${GITHUB_ORG}/${GITHUB_REPO}/releases?per_page=100" \
        2>/dev/null || true)

    if [[ -n "$api_json" ]]; then
        # Portable JSON extraction (works with GNU grep and macOS BSD awk/sed).
        local stable_tags=""
        stable_tags=$(printf '%s\n' "$api_json" | \
            awk '
                /"tag_name"[[:space:]]*:/ {
                    line = $0
                    sub(/.*"tag_name"[[:space:]]*:[[:space:]]*"/, "", line)
                    sub(/".*/, "", line)
                    tag = line
                }
                /"prerelease"[[:space:]]*:/ {
                    line = $0
                    sub(/.*"prerelease"[[:space:]]*:[[:space:]]*/, "", line)
                    sub(/[^a-z].*/, "", line)
                    if (tag ~ /^v[0-9]/ && line == "false") {
                        print tag
                    }
                    tag = ""
                }
            ' || true)
        local tag
        for tag in $stable_tags; do
            printf '%s\n' "$tag"
            break
        done
    fi

    # Always offer nightly as a fallback in case the stable release does not
    # carry the binary for this architecture (e.g. a failed platform build).
    printf '%s\n' "nightly"
}

verify_sha256() {
    local file="$1"
    local expected_hash="$2"
    local actual_hash=""

    if [[ -z "$expected_hash" ]]; then
        if [[ "${AEGIS_ALLOW_UNVERIFIED_INSTALL:-0}" == "1" ]]; then
            warn "SHA256 checksum missing for $file — continuing due to AEGIS_ALLOW_UNVERIFIED_INSTALL=1."
            return 0
        fi
        error "SHA256 checksum missing for $file. Refusing unverified install (set AEGIS_ALLOW_UNVERIFIED_INSTALL=1 to override)."
    fi
    
    if command -v sha256sum &>/dev/null; then
        actual_hash=$(sha256sum "$file" | awk '{print $1}')
    elif command -v shasum &>/dev/null; then
        actual_hash=$(shasum -a 256 "$file" | awk '{print $1}')
    elif command -v openssl &>/dev/null; then
        actual_hash=$(openssl dgst -sha256 "$file" | awk '{print $2}')
    else
        if [[ "${AEGIS_ALLOW_UNVERIFIED_INSTALL:-0}" == "1" ]]; then
            warn "No SHA256 tool found — continuing due to AEGIS_ALLOW_UNVERIFIED_INSTALL=1."
            return 0
        fi
        error "Neither sha256sum, shasum, nor openssl found. Refusing unverified install (set AEGIS_ALLOW_UNVERIFIED_INSTALL=1 to override)."
    fi
    
    if [[ "$expected_hash" != "$actual_hash" ]]; then
        error "SHA256 checksum verification failed for $file\nExpected: $expected_hash\nGot:      $actual_hash"
    fi
    success "SHA256 checksum verified for $(basename "$file")."
}

print_banner() {
    echo -e "${CYAN}"
    cat << "EOF"
    ___  _____ _____ _____ _____   _____ _____
   / _ \|  ___|  __ \_   _/  ___| |  _  /  ___|
  / /_\ \ |__ | |  \/ | | \ `--.  | | | \ `--.
  |  _  |  __|| | __  | |  `--. \ | | | |`--. \
  | | | | |___| |_\ \_| |_/\__/ / \ \_/ /\__/ /
  \_| |_\____/ \____/\___/\____/   \___/\____/
EOF
    echo -e "${NC}"
    echo -e "      Aegis OS Installer"
    echo -e "------------------------------------------------------------"
}

check_root() {
    if [[ "$EUID" -ne 0 ]]; then
        echo -e "${RED}[ERROR]${NC} Run as root: sudo bash install.sh" >&2
        exit 1
    fi
    touch "$LOG_FILE"
    chmod 600 "$LOG_FILE"
}

detect_arch() {
    case "$(uname -m)" in
        x86_64|amd64)  ARCH="x86_64" ;;
        aarch64|arm64) ARCH="arm64" ;;
        *)             error "Unsupported architecture: $(uname -m)" ;;
    esac
    log "Platform: ${OS_TYPE} / ${ARCH}"
}

is_port_in_use() {
    local port="$1"
    if command -v ss >/dev/null 2>&1; then
        ss -tln 2>/dev/null | grep -q ":${port} " && return 0
        return 1
    fi
    if command -v lsof >/dev/null 2>&1; then
        lsof -nP -iTCP:"${port}" -sTCP:LISTEN >/dev/null 2>&1 && return 0
        return 1
    fi
    return 1
}

pick_free_port_non_interactive() {
    local p
    for p in 8000 8080 8090; do
        if ! is_port_in_use "$p"; then
            AEGIS_HTTP_PORT="$p"
            return 0
        fi
    done
    error "Ports 8000, 8080, and 8090 are all in use. Free one port and retry."
}

# --- System Audit ---
# Picks the HTTP port for Aegis. If the default (8000) is already taken — common
# on shared servers — prompt for a free one instead of failing to bind.
detect_http_port() {
    local candidate=8000
    if ss -tulpn 2>/dev/null | grep -q ":${candidate} " || ss -tln 2>/dev/null | grep -q ":${candidate} "; then
        warn "Puerto ${candidate} en uso."
        
        # Non-interactive shell check
        if [ ! -t 0 ]; then
            candidate="8080"
            if ss -tulpn 2>/dev/null | grep -q ":${candidate} " || ss -tln 2>/dev/null | grep -q ":${candidate} "; then
                candidate="8090"
                if ss -tulpn 2>/dev/null | grep -q ":${candidate} " || ss -tln 2>/dev/null | grep -q ":${candidate} "; then
                    error "Puertos 8000, 8080 y 8090 ocupados. Liberá uno o instalá interactivo para elegir."
                fi
            fi
            warn "Shell no interactivo → usando puerto alternativo ${candidate}."
            AEGIS_HTTP_PORT="$candidate"
            log "Puerto HTTP Aegis: ${AEGIS_HTTP_PORT}"
            return
        fi

        echo ""
        echo -e "${YELLOW}¿Qué puerto HTTP debe usar Aegis?${NC}"
        local used_ports
        used_ports=$(ss -tulpn 2>/dev/null | grep LISTEN | grep -oP ':\K\d+(?= )' | sort -nu | tr '\n' ' ' || true)
        if [[ -n "$used_ports" ]]; then
            echo "  Puertos en uso detectados: $used_ports"
        fi
        read -rp "Puerto HTTP para Aegis [default: 8080]: " user_port
        candidate="${user_port:-8080}"
        
        # Verify that the candidate is also free
        while ss -tulpn 2>/dev/null | grep -q ":${candidate} " || ss -tln 2>/dev/null | grep -q ":${candidate} "; do
            warn "Puerto ${candidate} también en uso."
            read -rp "Elegí otro puerto: " candidate
        done
    fi
    AEGIS_HTTP_PORT="$candidate"
    log "Puerto HTTP Aegis: ${AEGIS_HTTP_PORT}"
}

# --- System Audit ---
run_system_audit() {
    log "Performing System Audit..."

    local cpu_cores ram_gb docker_status nvidia_status="Not Detected"
    cpu_cores=$(nproc)
    ram_gb=$(free -g | awk '/^Mem:/{print $2}')
    docker_status=$(command -v docker > /dev/null 2>&1 && echo "Installed" || echo "Missing")

    if command -v nvidia-smi > /dev/null 2>&1 && nvidia-smi > /dev/null 2>&1; then
        nvidia_status=$(nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null | head -n 1)
    fi

    if [ "${USE_TUI:-false}" = true ]; then
        if ! command -v dialog &> /dev/null; then
            apt-get update -qq && apt-get install -y dialog -qq >> "$LOG_FILE" 2>&1
        fi

        local report="System Audit Results:\n\n"
        report+="CPU Cores:    $cpu_cores\n"
        report+="Total RAM:    ${ram_gb}GB\n"
        report+="Docker:       $docker_status\n"
        report+="GPU:          $nvidia_status\n\n"

        if [ "$ram_gb" -lt 2 ]; then
            report+="[WARNING] Low RAM detected. Installation might be unstable."
        fi

        dialog --title "Aegis System Audit" --msgbox "$report" 15 60
    else
        echo "CPU Cores: $cpu_cores | RAM: ${ram_gb}GB | Docker: $docker_status | GPU: $nvidia_status"
    fi

    # Detect conflict and assign customizable port
    detect_http_port
}

# --- UI Menus ---
show_main_menu() {
    if [[ "$ADVANCED_INSTALL" != "true" ]]; then
        print_banner
        log "Modo Express activado (Nativo + Setup Web en 1 paso). Usa --advanced para opciones de Docker/Caddy."
        return
    fi
    if [ ! -t 0 ]; then
        log "Non-interactive shell detected. Defaulting to Native mode."
        return
    fi

    print_banner
    echo -e "${YELLOW}--- CONFIGURACIÓN DE DESPLIEGUE ---${NC}"
    echo "Seleccione el modo de instalación:"
    echo "  [1] Nativo (Directo en el Host, máximo rendimiento) [DEFAULT]"
    echo "  [2] Docker (Aisla dependencias, más limpio)"
    read -rp "Selección [1-2]: " mode_choice
    case "${mode_choice:-1}" in
        2) INSTALL_MODE="2" ;;
        *) INSTALL_MODE="1" ;;
    esac

    echo ""
    echo -e "${YELLOW}--- PREFERENCIA COGNITIVA (IA) ---${NC}"
    echo "Aegis necesita saber cómo procesar instrucciones:"
    echo "  [1] Cloud Only     (Usa OpenRouter/OpenAI, requiere internet, muy inteligente) [DEFAULT]"
    echo "  [2] Local Only     (Usa Ollama/Llama.cpp local, privacidad total, requiere GPU/RAM)"
    echo "  [3] Hybrid Smart   (Aegis decide: local para tareas simples, nube para complejas)"
    read -rp "Selección [1-3]: " ia_choice
    case "${ia_choice:-1}" in
        2) export AEGIS_INIT_PREF="LocalOnly" ;;
        3) export AEGIS_INIT_PREF="HybridSmart" ;;
        *) export AEGIS_INIT_PREF="CloudOnly" ;;
    esac

    echo ""
    echo -e "${YELLOW}--- PERFIL DE HARDWARE ---${NC}"
    echo "Defina la potencia de este nodo:"
    echo "  [1] Tier 1 (Low End / Laptop / VPS) [DEFAULT]"
    echo "  [2] Tier 2 (Workstation / RTX 3060+)"
    echo "  [3] Tier 3 (SRE Grade / A100 / H100 Cluster)"
    read -rp "Selección [1-3]: " hw_choice
    export HW_PROFILE="${hw_choice:-1}"

    echo ""
    echo -e "${YELLOW}--- ACCESO HTTPS (recomendado para voz y acceso remoto) ---${NC}"
    echo "  [1] Sin HTTPS — solo acceso local en http://IP:8000 [DEFAULT]"
    echo "  [2] Con HTTPS — requiere un dominio apuntando a este servidor"
    echo "      (Let's Encrypt automático via Caddy)"
    read -rp "Selección [1-2]: " https_choice
    case "${https_choice:-1}" in
        2) SETUP_HTTPS="true" ;;
        *) SETUP_HTTPS="false" ;;
    esac

    SETUP_CADDY="false"
    if [[ "$SETUP_HTTPS" == "true" ]]; then
        local pub_ip
        pub_ip=$(curl -s ifconfig.me 2>/dev/null || echo 'desconocida')
        echo ""
        echo -e "${YELLOW}Requisitos para HTTPS:${NC}"
        echo "  1. Tu dominio debe apuntar a tu IP pública: ${pub_ip}"
        echo "  2. Puertos 80 y 443 deben estar abiertos en tu router"
        echo ""
        read -rp "¿Cumplís estos requisitos? [s/N]: " ready
        if [[ "$ready" != "s" && "$ready" != "S" ]]; then
            SETUP_HTTPS="false"
            SETUP_CADDY="false"
        else
            read -rp "Dominio (ej: aegis.midominio.com): " AEGIS_DOMAIN
            read -rp "Email para Let's Encrypt (para notificaciones de renovación): " AEGIS_EMAIL
            
            echo ""
            echo -e "${YELLOW}--- REVERSE PROXY ---${NC}"
            echo "¿Este servidor ya tiene un reverse proxy (nginx, Caddy, NPM, Traefik)?"
            echo "  [1] No — Aegis instala y configura Caddy automáticamente"
            echo "  [2] Sí — Solo expongo Aegis en un puerto interno, yo configuro el proxy"
            read -rp "Selección [1-2, default 2]: " proxy_choice
            case "${proxy_choice:-2}" in
                1) SETUP_CADDY="true" ;;
                *) SETUP_CADDY="false" ;;
            esac
        fi
    fi

    echo ""
    echo -e "${YELLOW}--- CONFIGURACIÓN DEL MOTOR DE IA ---${NC}"
    echo -e "Aegis necesita al menos un proveedor de IA para funcionar."
    echo ""
    echo "  [1] OpenRouter  — acceso a 100+ modelos con una sola API key"
    echo "                    (recomendado: claude-3-haiku, gpt-4o-mini)"
    echo "                    Obtené tu key en: https://openrouter.ai/keys"
    echo ""
    echo "  [2] OpenAI      — GPT-4o, GPT-4o-mini"
    echo "                    Obtené tu key en: https://platform.openai.com/api-keys"
    echo ""
    echo "  [3] Anthropic   — Claude 3.5 Haiku, Claude 3 Opus"
    echo "                    Obtené tu key en: https://console.anthropic.com/keys"
    echo ""
    echo "  [4] Configurar después — el sistema arranca pero los agentes"
    echo "                           no van a funcionar hasta que configures"
    echo "                           un proveedor desde la UI"
    echo ""
    read -rp "Selección [1-4]: " provider_choice

    AI_PROVIDER=""
    AI_API_KEY=""
    AI_MODEL=""

    case "${provider_choice:-4}" in
        1)
            AI_PROVIDER="openrouter"
            read -rp "OpenRouter API Key (sk-or-...): " AI_API_KEY
            echo ""
            echo "Modelo recomendado: anthropic/claude-3-haiku (rápido, económico)"
            echo "Otros: openai/gpt-4o-mini, meta-llama/llama-3.1-8b-instruct:free"
            read -rp "Modelo [default: anthropic/claude-3-haiku]: " AI_MODEL
            AI_MODEL="${AI_MODEL:-anthropic/claude-3-haiku}"
            ;;
        2)
            AI_PROVIDER="openai"
            read -rp "OpenAI API Key (sk-...): " AI_API_KEY
            read -rp "Modelo [default: gpt-4o-mini]: " AI_MODEL
            AI_MODEL="${AI_MODEL:-gpt-4o-mini}"
            ;;
        3)
            AI_PROVIDER="anthropic"
            read -rp "Anthropic API Key (sk-ant-...): " AI_API_KEY
            read -rp "Modelo [default: claude-3-5-haiku-20241022]: " AI_MODEL
            AI_MODEL="${AI_MODEL:-claude-3-5-haiku-20241022}"
            ;;
        4)
            warn "Sin proveedor configurado. Los agentes no funcionarán hasta configurar uno en la UI."
            AI_PROVIDER="none"
            ;;
        *)
            warn "Selección inválida. Sin proveedor configurado."
            AI_PROVIDER="none"
            ;;
    esac

    if [[ -n "$AI_API_KEY" ]]; then
        log "Proveedor: ${AI_PROVIDER}, Modelo: ${AI_MODEL}"
    fi

}

show_inference_profile_menu() {
    if [[ "$ADVANCED_INSTALL" != "true" ]] || [ ! -t 0 ]; then
        INFERENCE_PROFILE="cloud"
        return
    fi

    echo ""
    echo "┌─────────────────────────────────────────────────────────────┐"
    echo "│              AEGIS OS — INFERENCE PROFILE                   │"
    echo "├─────────────────────────────────────────────────────────────┤"
    echo "│  [1] Cloud only  — API keys (OpenRouter, OpenAI, etc.)      │"
    echo "│      Recommended for VPS/servers without local GPU          │"
    echo "│                                                             │"
    echo "│  [2] Local only  — Ollama / local models (no API keys)     │"
    echo "│      Recommended for air-gapped or GPU-equipped machines    │"
    echo "│                                                             │"
    echo "│  [3] Hybrid      — Cloud + local fallback                  │"
    echo "│      Best of both worlds if you have GPU + API keys        │"
    echo "└─────────────────────────────────────────────────────────────┘"
    echo ""
    read -rp "Selection [1-3, default 1]: " choice
    case "${choice:-1}" in
        2) INFERENCE_PROFILE="local" ;;
        3) INFERENCE_PROFILE="hybrid" ;;
        *) INFERENCE_PROFILE="cloud" ;;
    esac
    log "Inference profile: ${INFERENCE_PROFILE}"
}



install_dependencies() {
    log "Updating package lists..."
    apt-get update -qq >> "$LOG_FILE" 2>&1

    local deps=("curl" "openssl" "ca-certificates" "tar")
    if [[ "$INSTALL_MODE" == "2" ]]; then
        deps+=("docker.io" "docker-compose-v2")
    fi

    for dep in "${deps[@]}"; do
        if ! command -v "$dep" &>/dev/null; then
            log "Installing ${dep}..."
            apt-get install -y "$dep" -qq >> "$LOG_FILE" 2>&1 || warn "Could not install $dep"
        fi
    done
}

install_cloudflared() {
    if command -v cloudflared &>/dev/null; then
        log "cloudflared ya instalado — omitiendo"
        return
    fi
    log "Instalando cloudflared (tunnel remoto)..."
    local arch_str="amd64"
    [[ "$(uname -m)" == "aarch64" ]] && arch_str="arm64"
    local url="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-${arch_str}"
    
    # Limpia instalaciones previas rotas
    rm -f /usr/bin/cloudflared /usr/local/bin/cloudflared
    
    # Intenta instalar en /usr/bin que es el PATH estándar para servicios
    if curl -L --fail --silent "$url" -o /usr/bin/cloudflared && chmod 755 /usr/bin/cloudflared; then
        success "cloudflared instalado en /usr/bin"
    elif curl -L --fail --silent "$url" -o /usr/local/bin/cloudflared && chmod 755 /usr/local/bin/cloudflared; then
        success "cloudflared instalado en /usr/local/bin"
    else
        warn "No se pudo instalar cloudflared — acceso remoto deshabilitado"
    fi
}

install_caddy() {
    if command -v caddy &>/dev/null; then
        log "Caddy ya instalado — omitiendo"
        return
    fi
    log "Instalando Caddy..."
    apt-get install -y debian-keyring debian-archive-keyring apt-transport-https -qq >> "$LOG_FILE" 2>&1
    curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' \
        | gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
    curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' \
        | tee /etc/apt/sources.list.d/caddy-stable.list
    apt-get update -qq >> "$LOG_FILE" 2>&1
    apt-get install -y caddy -qq >> "$LOG_FILE" 2>&1
    success "Caddy instalado"
}

configure_caddy() {
    local domain="$1"
    local email="$2"

    cat > /etc/caddy/Caddyfile <<EOF
{
    email ${email}
}

${domain} {
    reverse_proxy localhost:${AEGIS_HTTP_PORT}

    @websockets {
        header Connection *Upgrade*
        header Upgrade websocket
    }
    reverse_proxy @websockets localhost:${AEGIS_HTTP_PORT}
}
EOF

    systemctl enable caddy >> "$LOG_FILE" 2>&1
    systemctl restart caddy >> "$LOG_FILE" 2>&1
    success "Caddy configurado para ${domain}"
    success "HTTPS automático via Let's Encrypt"
}

install_native() {
    log "Starting native installation..."

    if [[ "$SETUP_HTTPS" == "true" && "$SETUP_CADDY" == "true" ]]; then
        install_caddy
    elif [[ "${AEGIS_ENABLE_CLOUDFLARE_TUNNEL:-0}" == "1" ]]; then
        install_cloudflared
    fi

    if ! id -u aegis >/dev/null 2>&1; then
        log "Creating 'aegis' system user..."
        useradd --system --no-create-home --shell /sbin/nologin aegis >> "$LOG_FILE" 2>&1
    fi

    mkdir -p "$CONFIG_DIR" "$DATA_DIR" "$UI_DIST_PATH"
    mkdir -p "$DATA_DIR/logs" "$DATA_DIR/plugins" "$DATA_DIR/users"
    chown -R aegis:aegis "$DATA_DIR"
    chmod -R 750 "$DATA_DIR"

    local bin_file
    bin_file="ank-server-linux-${ARCH}.tar.gz"

    # CORE-457: try the resolved stable tag first, then fall back to nightly if
    # that release does not actually carry the Linux binary for this arch.
    local candidates=()
    mapfile -t candidates < <(resolve_release_candidates)
    local release_url=""
    local candidate
    for candidate in "${candidates[@]}"; do
        [[ -n "$candidate" ]] || continue
        local candidate_url="https://github.com/${GITHUB_ORG}/${GITHUB_REPO}/releases/download/${candidate}"
        log "Downloading ank-server binary (${candidate})..."
        rm -f "/tmp/${bin_file}"
        if curl -L --fail --progress-bar "${candidate_url}/${bin_file}" -o "/tmp/${bin_file}"; then
            RELEASE_TAG="$candidate"
            release_url="$candidate_url"
            break
        fi
        warn "Release '${candidate}' no tiene ${bin_file} — probando el siguiente canal..."
    done
    [[ -n "$release_url" ]] || error "No se pudo descargar ${bin_file} desde ningún canal (probados: ${candidates[*]})."
    success "Canal de release: ${RELEASE_TAG}"

    local bin_sha
    bin_sha=$(curl -L --fail --silent "${release_url}/${bin_file}.sha256" | awk '{print $1}')
    if [[ -n "$bin_sha" ]]; then
        verify_sha256 "/tmp/${bin_file}" "$bin_sha"
    else
        warn "Suma de comprobación SHA256 no encontrada para ${bin_file} — procediendo con advertencia."
    fi

    tar -xzf "/tmp/${bin_file}" -C "/tmp/"
    mv "/tmp/ank-server-linux-${ARCH}" "${BIN_DIR}/ank-server"
    chmod +x "${BIN_DIR}/ank-server"
    mv "/tmp/ank-cli-linux-${ARCH}" "${BIN_DIR}/ank-cli"
    chmod +x "${BIN_DIR}/ank-cli"
    rm "/tmp/${bin_file}"

    # CORE-459: a release binary built against a newer glibc copies fine but
    # dies at exec time with `GLIBC_x.y not found`, leaving a crash-looping
    # systemd unit. Detect it now, before installing the service, and explain
    # exactly why instead of failing later with a generic health timeout.
    if ! "${BIN_DIR}/ank-server" --version >/dev/null 2>&1; then
        local run_err host_glibc
        run_err=$("${BIN_DIR}/ank-server" --version 2>&1 || true)
        host_glibc=$(ldd --version 2>/dev/null | head -1 || true)
        error "El binario de ank-server no puede ejecutarse en este host: ${run_err}. Host: ${host_glibc:-unknown}. Se requiere un release compilado contra una glibc igual o anterior a la del sistema."
    fi
    success "ank-server → ${BIN_DIR}/ank-server"
    success "ank-cli → ${BIN_DIR}/ank-cli"

    log "Downloading UI assets..."
    curl -L --fail --progress-bar \
        "${release_url}/ui-dist.tar.gz" -o "/tmp/ui-dist.tar.gz" \
        || error "Failed to download UI assets."
    local ui_sha
    ui_sha=$(curl -L --fail --silent "${release_url}/ui-dist.tar.gz.sha256" | awk '{print $1}')
    if [[ -n "$ui_sha" ]]; then
        verify_sha256 "/tmp/ui-dist.tar.gz" "$ui_sha"
    else
        warn "Suma de comprobación SHA256 no encontrada para ui-dist.tar.gz — procediendo con advertencia."
    fi
    tar -xzf "/tmp/ui-dist.tar.gz" -C "$UI_DIST_PATH"
    rm "/tmp/ui-dist.tar.gz"
    chown -R aegis:aegis "$UI_DIST_PATH"
    success "UI assets → ${UI_DIST_PATH}"

    download_release_tarball() {
        local archive="$1"
        local target_dir="$2"
        local label="$3"
        local missing_msg="$4"
        mkdir -p "$target_dir"
        if curl -L --fail --progress-bar \
            "${release_url}/${archive}" -o "/tmp/${archive}" 2>/dev/null; then
            local archive_sha
            archive_sha=$(curl -L --fail --silent "${release_url}/${archive}.sha256" | awk '{print $1}')
            if [[ -n "$archive_sha" ]]; then
                verify_sha256 "/tmp/${archive}" "$archive_sha"
            fi
            tar -xzf "/tmp/${archive}" -C "$target_dir"
            rm -f "/tmp/${archive}"
            chown -R aegis:aegis "$target_dir"
            success "${label} → ${target_dir}"
        else
            rm -f "/tmp/${archive}"
            warn "${missing_msg}"
        fi
    }

    log "Downloading agent instruction files..."
    download_release_tarball "agents-config.tar.gz" "$CONFIG_DIR/agents" "Agent instruction files" "agents-config.tar.gz not in release — using compiled-in fallbacks"

    log "Downloading domain modules..."
    download_release_tarball "modules-config.tar.gz" "$CONFIG_DIR/modules" "Domain modules" "modules-config.tar.gz not in release — skipping"

    log "Downloading WhatsApp bridge..."
    download_release_tarball "whatsapp-bridge.tar.gz" "$INSTALL_ROOT/whatsapp_bridge" "WhatsApp bridge" "whatsapp-bridge.tar.gz not in release — skipping"

    log "Downloading Antigravity bridge..."
    download_release_tarball "antigravity-bridge.tar.gz" "$INSTALL_ROOT/antigravity_bridge" "Antigravity bridge" "antigravity-bridge.tar.gz not in release — skipping"

    # Install aegis CLI
    log "Installing aegis CLI..."
    local script_dir
    script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    if [[ -f "${script_dir}/aegis" ]]; then
        cp "${script_dir}/aegis" "${BIN_DIR}/aegis"
    else
        curl -L --fail --silent \
            "https://raw.githubusercontent.com/${GITHUB_ORG}/${GITHUB_REPO}/main/installer/aegis" \
            -o "${BIN_DIR}/aegis" >> "$LOG_FILE" 2>&1 \
            || warn "Could not download aegis CLI"
    fi
    chmod +x "${BIN_DIR}/aegis"
    success "aegis CLI installed → ${BIN_DIR}/aegis"

    # Generate plugin signing keys
    local keys_dir="${DATA_DIR}/keys"
    local priv_key_path="${keys_dir}/plugin_signer.key"
    local pub_key_path="${keys_dir}/plugin_signer.pub"
    local pub_key=""

    if [[ -x "${BIN_DIR}/ank-cli" ]]; then
        mkdir -p "${keys_dir}"
        chown aegis:aegis "${keys_dir}" 2>/dev/null || true
        chmod 750 "${keys_dir}" 2>/dev/null || true
        
        if [[ ! -f "${priv_key_path}" || ! -f "${pub_key_path}" ]]; then
            log "Generating plugin signing keys via ank-cli..."
            if "${BIN_DIR}/ank-cli" keygen --secret "${priv_key_path}" --public "${pub_key_path}" >> "$LOG_FILE" 2>&1; then
                chown aegis:aegis "${priv_key_path}" "${pub_key_path}" 2>/dev/null || true
                chmod 600 "${priv_key_path}" "${pub_key_path}" 2>/dev/null || true
                success "Plugin signing keys generated successfully at ${keys_dir}"
            else
                warn "Failed to generate plugin keys via ank-cli. Server will auto-generate on first boot."
            fi
        else
            log "Plugin signing keys already exist — skipping generation"
        fi
        
        if [[ -f "${pub_key_path}" ]]; then
            pub_key=$(tr -d ' \n' < "${pub_key_path}" || true)
        fi
    else
        warn "ank-cli binary not found or not executable. Key generation skipped."
    fi

    # Generate environment file
    if [[ ! -f "$ENV_FILE" ]]; then
        log "Generating AEGIS_ROOT_KEY..."
        local root_key
        root_key=$(openssl rand -hex 32)
        cat > "$ENV_FILE" <<EOF
AEGIS_ROOT_KEY=${root_key}
AEGIS_DATA_DIR=${DATA_DIR}
AEGIS_AGENTS_CONFIG_DIR=${CONFIG_DIR}/agents
AEGIS_MODULES_DIR=${CONFIG_DIR}/modules
AEGIS_WHATSAPP_BRIDGE_DIR=${INSTALL_ROOT}/whatsapp_bridge
AEGIS_ANTIGRAVITY_BRIDGE_DIR=${INSTALL_ROOT}/antigravity_bridge
AEGIS_MODEL_PROFILE=${INFERENCE_PROFILE}
AEGIS_HTTP_PORT=${AEGIS_HTTP_PORT}
ANK_HTTP_PORT=${AEGIS_HTTP_PORT}
UI_DIST_PATH=${UI_DIST_PATH}
HW_PROFILE=${HW_PROFILE:-1}
DEFAULT_MODEL_PREF=${AEGIS_INIT_PREF:-CloudOnly}
EOF
        if [[ -n "${pub_key:-}" ]]; then
            echo "AEGIS_PLUGIN_ROOT_KEY=${pub_key}" >> "$ENV_FILE"
            success "Plugin root key written to ${ENV_FILE}"
        else
            log "No plugin root key available yet. Server will auto-generate it on first boot."
        fi

        if [[ "$SETUP_HTTPS" == "true" && -n "$AEGIS_DOMAIN" ]]; then
            echo "AEGIS_DOMAIN=${AEGIS_DOMAIN}" >> "$ENV_FILE"
            echo "AEGIS_BASE_URL=https://${AEGIS_DOMAIN}" >> "$ENV_FILE"
        fi
        # CORE-285: Escribir configuración del motor de IA
        if [[ "${AI_PROVIDER:-none}" != "none" && -n "${AI_API_KEY:-}" ]]; then
            cat >> "$ENV_FILE" <<EOF
AEGIS_DEFAULT_PROVIDER=${AI_PROVIDER}
AEGIS_DEFAULT_MODEL=${AI_MODEL}
AEGIS_DEFAULT_API_KEY=${AI_API_KEY}
EOF
            success "Motor de IA configurado: ${AI_PROVIDER} / ${AI_MODEL}"
        fi
        chmod 640 "$ENV_FILE"
        chown aegis:aegis "$ENV_FILE"
        success "Environment file → ${ENV_FILE}"
        success "Inference profile: ${INFERENCE_PROFILE}"
    else
        warn "Existing ${ENV_FILE} preserved."
        # Asegurar que las vars requeridas están presentes
        grep -q "UI_DIST_PATH"                  "$ENV_FILE" || echo "UI_DIST_PATH=${UI_DIST_PATH}"                                       >> "$ENV_FILE"
        grep -q "AEGIS_DATA_DIR"                "$ENV_FILE" || echo "AEGIS_DATA_DIR=${DATA_DIR}"                                         >> "$ENV_FILE"
        grep -q "AEGIS_MODEL_PROFILE"           "$ENV_FILE" || echo "AEGIS_MODEL_PROFILE=${INFERENCE_PROFILE}"                           >> "$ENV_FILE"
        grep -q "AEGIS_AGENTS_CONFIG_DIR"       "$ENV_FILE" || echo "AEGIS_AGENTS_CONFIG_DIR=${CONFIG_DIR}/agents"                       >> "$ENV_FILE"
        grep -q "AEGIS_MODULES_DIR"             "$ENV_FILE" || echo "AEGIS_MODULES_DIR=${CONFIG_DIR}/modules"                            >> "$ENV_FILE"
        grep -q "AEGIS_WHATSAPP_BRIDGE_DIR"     "$ENV_FILE" || echo "AEGIS_WHATSAPP_BRIDGE_DIR=${INSTALL_ROOT}/whatsapp_bridge"          >> "$ENV_FILE"
        grep -q "AEGIS_ANTIGRAVITY_BRIDGE_DIR"  "$ENV_FILE" || echo "AEGIS_ANTIGRAVITY_BRIDGE_DIR=${INSTALL_ROOT}/antigravity_bridge"    >> "$ENV_FILE"
        grep -q "AEGIS_HTTP_PORT"               "$ENV_FILE" || echo "AEGIS_HTTP_PORT=${AEGIS_HTTP_PORT}"                                 >> "$ENV_FILE"
        grep -q "ANK_HTTP_PORT"                 "$ENV_FILE" || echo "ANK_HTTP_PORT=${AEGIS_HTTP_PORT}"                                   >> "$ENV_FILE"
        
        # Backfill on upgrade
        if ! grep -qE "^(AEGIS_PLUGIN_ROOT_KEY|AEGIS_ALLOW_INSECURE_PLUGINS)=" "$ENV_FILE"; then
            if [[ -n "${pub_key:-}" ]]; then
                echo "AEGIS_PLUGIN_ROOT_KEY=${pub_key}" >> "$ENV_FILE"
                success "Backfilled AEGIS_PLUGIN_ROOT_KEY from generated keypair"
            else
                log "No plugin root key found. Server will auto-generate it on first boot."
            fi
        fi
    fi

    # Write mode file
    echo "native" > "$CONFIG_DIR/mode"

    # Install systemd service
    log "Installing systemd service..."
    cat > /etc/systemd/system/aegis.service <<EOF
[Unit]
Description=Aegis OS — Cognitive Operating System
Documentation=https://github.com/${GITHUB_ORG}/${GITHUB_REPO}
After=network.target

[Service]
Type=simple
User=aegis
Group=aegis
EnvironmentFile=${ENV_FILE}
Environment=RUST_LOG=info
ExecStart=${BIN_DIR}/ank-server
Restart=on-failure
RestartSec=5s
TimeoutStopSec=10s
ReadWritePaths=${DATA_DIR} ${CONFIG_DIR} ${INSTALL_ROOT}
StandardOutput=journal+console
StandardError=journal+console
NoNewPrivileges=true
ProtectSystem=full
ProtectHome=true

[Install]
WantedBy=multi-user.target
EOF

    {
        systemctl daemon-reload
        systemctl enable aegis.service
        systemctl start aegis.service
    } >> "$LOG_FILE" 2>&1
    success "Systemd service and CLI installed."

    if [[ "$SETUP_HTTPS" == "true" && -n "$AEGIS_DOMAIN" ]]; then
        configure_caddy "$AEGIS_DOMAIN" "$AEGIS_EMAIL"
    fi
}

install_docker() {
    log "Starting Docker installation..."
    mkdir -p "$CONFIG_DIR"
    mkdir -p "$INSTALL_ROOT"

    local raw_url="https://raw.githubusercontent.com/${GITHUB_ORG}/${GITHUB_REPO}/main/installer/docker-compose.yml"
    log "Fetching docker-compose.yml..."
    curl -L --fail --silent \
        "$raw_url" \
        -o "${INSTALL_ROOT}/docker-compose.yml" >> "$LOG_FILE" 2>&1 \
        || error "Failed to download docker-compose.yml"

    if [[ ! -f "${INSTALL_ROOT}/.env" ]]; then
        local root_key
        root_key=$(openssl rand -hex 32)
        cat > "${INSTALL_ROOT}/.env" <<EOF
AEGIS_ROOT_KEY=${root_key}
AEGIS_MODEL_PROFILE=${INFERENCE_PROFILE}
AEGIS_HTTP_PORT=${AEGIS_HTTP_PORT}
HW_PROFILE=${HW_PROFILE:-1}
DEFAULT_MODEL_PREF=${AEGIS_INIT_PREF:-CloudOnly}
EOF
        chmod 600 "${INSTALL_ROOT}/.env"
        success "Docker .env created → ${INSTALL_ROOT}/.env"
        success "Inference profile: ${INFERENCE_PROFILE}"
    else
        warn ".env already exists — preserving existing keys."
        grep -q "AEGIS_MODEL_PROFILE" "${INSTALL_ROOT}/.env" \
            || echo "AEGIS_MODEL_PROFILE=${INFERENCE_PROFILE}" >> "${INSTALL_ROOT}/.env"
    fi



    mkdir -p "$CONFIG_DIR"
    echo "docker" > "$CONFIG_DIR/mode"

    local script_dir
    script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    if [[ -f "${script_dir}/aegis" ]]; then
        cp "${script_dir}/aegis" "${BIN_DIR}/aegis"
        chmod +x "${BIN_DIR}/aegis"
    fi

    log "Pulling image and starting containers..."
    { cd "$INSTALL_ROOT" && docker compose up -d; } >> "$LOG_FILE" 2>&1 \
        || error "Docker Compose failed. Check ${LOG_FILE} for details."

    success "Docker installation complete."
}

wait_and_show() {
    local PROTOCOL="http"
    local CURL_FLAGS=("-s")

    log "Waiting for Aegis to initialize (max 60s)..."
    local attempts=0
    while [[ $attempts -lt 30 ]]; do
        if curl "${CURL_FLAGS[@]}" "${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}/health" 2>/dev/null | grep -q "Online"; then
            break
        fi
        sleep 2
        attempts=$((attempts + 1))
    done

    if curl "${CURL_FLAGS[@]}" "${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}/health" 2>/dev/null | grep -q "Online"; then
        success "Aegis is UP at ${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}"

        local token=""
        if [[ "${INSTALL_MODE}" == "1" ]]; then
            token=$(journalctl -u aegis --since "5 min ago" --no-pager 2>/dev/null \
                | grep -oP '(?<=setup_token=)\S+' | tail -n 1 || true)
        else
            token=$(docker compose -f "${INSTALL_ROOT}/docker-compose.yml" logs ank-server 2>&1 \
                | grep -oP '(?<=setup_token=)\S+' | tail -n 1 || true)
        fi

        local tunnel_url=""
        local conn_info
        conn_info=$(curl -s "${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}/api/system/connection-info" || true)
        if [[ -n "$conn_info" ]]; then
            tunnel_url=$(echo "$conn_info" | grep -oP '(?<="tunnel_url":")[^"]+')
        fi

        echo ""
        echo -e "${GREEN}################################################################${NC}"
        echo -e "${GREEN}#          AEGIS OS — INSTALLATION COMPLETE                    #${NC}"
        echo -e "${GREEN}################################################################${NC}"
        echo ""
        local ip
        ip=$(hostname -I 2>/dev/null | awk '{print $1}') || ip="localhost"

        echo -e "  Inference profile: ${CYAN}${INFERENCE_PROFILE}${NC}"
        if [[ "${AI_PROVIDER:-none}" != "none" ]]; then
            echo -e "  Motor de IA: ${CYAN}${AI_PROVIDER} / ${AI_MODEL}${NC}"
        else
            echo -e "  Configuracion inicial: ${GREEN}Setup Rapido de 1 paso en el navegador${NC}"
        fi
        echo ""

        if [[ "$SETUP_HTTPS" == "true" && "$SETUP_CADDY" == "true" && -n "$AEGIS_DOMAIN" ]]; then
            echo -e "${GREEN}  Acceso HTTPS:${NC}"
            echo -e "  ${CYAN}https://${AEGIS_DOMAIN}${NC}"
            echo -e "  Certificado: Let's Encrypt (renovación automática)"
            echo ""
        elif [[ "$SETUP_HTTPS" == "true" && "$SETUP_CADDY" == "false" ]]; then
            echo -e "${GREEN}  Aegis corriendo internamente en: http://localhost:${AEGIS_HTTP_PORT}${NC}"
            echo -e "  Para exponerlo públicamente, agregá un Proxy Host en tu reverse proxy:"
            echo -e "    → Forward Hostname: localhost"
            echo -e "    → Forward Port:     ${AEGIS_HTTP_PORT}"
            echo -e "    → Websockets:       ${GREEN}habilitado${NC} (requerido para chat y agentes)"
            echo ""
        elif [[ -n "$tunnel_url" ]]; then
            echo -e "${GREEN}  Remote Access (HTTPS):${NC}"
            echo -e "  ${CYAN}${tunnel_url}${NC}"
            echo ""
        fi

        echo -e "${GREEN}  Abri tu navegador para completar el Setup en 1 paso:${NC}"
        echo -e "    Local:   ${CYAN}${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}${NC}"
        echo -e "    Red LAN: ${CYAN}${PROTOCOL}://${ip}:${AEGIS_HTTP_PORT}${NC}"
        if [[ -n "$token" ]]; then
            echo ""
            echo -e "  Setup Enterprise / Remoto (opcional):"
            echo -e "    ${PROTOCOL}://${ip}:${AEGIS_HTTP_PORT}?setup_token=${token}"
        fi

        if [[ "$SETUP_HTTPS" != "true" && -z "$tunnel_url" ]]; then
            echo ""
            echo -e "  ${CYAN}Tip:${NC} Put Aegis behind Caddy, Nginx, Tailscale, or your reverse proxy for HTTPS."
        fi
        echo -e "${GREEN}################################################################${NC}"
        echo ""
        echo -e "  Log file: ${LOG_FILE}"

        if [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
            if command -v xdg-open &>/dev/null; then
                xdg-open "${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}" >/dev/null 2>&1 || true
            elif command -v open &>/dev/null; then
                open "${PROTOCOL}://localhost:${AEGIS_HTTP_PORT}" >/dev/null 2>&1 || true
            fi
        fi
    else
        warn "Health check timed out. Check: journalctl -u aegis -n 50"
    fi
}

install_user_mode() {
    local user_bin_dir="${HOME}/.local/bin"
    local user_data_dir="${HOME}/.local/share/aegis"
    local user_ui_dir="${user_data_dir}/ui"
    local user_config_dir="${HOME}/.config/aegis"
    local user_env_file="${user_config_dir}/aegis.env"
    LOG_FILE="${user_data_dir}/install.log"

    mkdir -p "$user_bin_dir" "$user_data_dir/logs" "$user_data_dir/plugins" "$user_data_dir/users" \
        "$user_ui_dir" "$user_config_dir/agents" "$user_config_dir/modules"
    touch "$LOG_FILE"
    chmod 600 "$LOG_FILE"

    print_banner
    log "Starting user-mode installation (${OS_TYPE}/${ARCH}) — no sudo required."
    detect_arch
    pick_free_port_non_interactive
    log "HTTP port: ${AEGIS_HTTP_PORT}"

    local archive_file=""
    if [[ "$OS_TYPE" == "macos" ]]; then
        if ! command -v unzip >/dev/null 2>&1; then
            error "'unzip' is required on macOS to extract the release archive."
        fi
        archive_file="ank-server-macos-${ARCH}.zip"
    else
        archive_file="ank-server-linux-${ARCH}.tar.gz"
    fi

    local release_url=""
    local candidate=""
    local tried=""
    local tmp_dir
    tmp_dir=$(mktemp -d)
    # shellcheck disable=SC2064
    trap "rm -rf '$tmp_dir'" EXIT

    while IFS= read -r candidate; do
        [[ -n "$candidate" ]] || continue
        tried="${tried} ${candidate}"
        local candidate_url="https://github.com/${GITHUB_ORG}/${GITHUB_REPO}/releases/download/${candidate}"
        log "Downloading ${archive_file} (${candidate})..."
        if curl -L --fail --progress-bar "${candidate_url}/${archive_file}" -o "${tmp_dir}/${archive_file}"; then
            RELEASE_TAG="$candidate"
            release_url="$candidate_url"
            break
        fi
        warn "Release '${candidate}' does not ship ${archive_file} — trying next channel..."
    done < <(resolve_release_candidates)

    [[ -n "$release_url" ]] || error "Could not download ${archive_file} from any release channel (tried:${tried})."
    success "Release channel: ${RELEASE_TAG}"

    local bin_sha=""
    bin_sha=$(curl -L --fail --silent "${release_url}/${archive_file}.sha256" | awk '{print $1}' || true)
    if [[ -n "$bin_sha" ]]; then
        verify_sha256 "${tmp_dir}/${archive_file}" "$bin_sha"
    else
        warn "SHA256 checksum not found for ${archive_file} — continuing with warning."
    fi

    if [[ "$OS_TYPE" == "macos" ]]; then
        unzip -oq "${tmp_dir}/${archive_file}" -d "$tmp_dir"
        mv "${tmp_dir}/ank-server-macos-${ARCH}" "${user_bin_dir}/ank-server"
        mv "${tmp_dir}/ank-cli-macos-${ARCH}" "${user_bin_dir}/ank-cli"
        chmod +x "${user_bin_dir}/ank-server" "${user_bin_dir}/ank-cli"
        xattr -d com.apple.quarantine "${user_bin_dir}/ank-server" "${user_bin_dir}/ank-cli" 2>/dev/null || true
    else
        tar -xzf "${tmp_dir}/${archive_file}" -C "$tmp_dir"
        mv "${tmp_dir}/ank-server-linux-${ARCH}" "${user_bin_dir}/ank-server"
        mv "${tmp_dir}/ank-cli-linux-${ARCH}" "${user_bin_dir}/ank-cli"
        chmod +x "${user_bin_dir}/ank-server" "${user_bin_dir}/ank-cli"
    fi

    if ! "${user_bin_dir}/ank-server" --version >/dev/null 2>&1; then
        local run_err
        run_err=$("${user_bin_dir}/ank-server" --version 2>&1 || true)
        error "Downloaded ank-server binary failed to run: ${run_err}"
    fi
    success "ank-server -> ${user_bin_dir}/ank-server"

    log "Downloading UI assets..."
    curl -L --fail --progress-bar \
        "${release_url}/ui-dist.tar.gz" -o "${tmp_dir}/ui-dist.tar.gz" \
        || error "Failed to download UI assets."
    local ui_sha=""
    ui_sha=$(curl -L --fail --silent "${release_url}/ui-dist.tar.gz.sha256" | awk '{print $1}' || true)
    if [[ -n "$ui_sha" ]]; then
        verify_sha256 "${tmp_dir}/ui-dist.tar.gz" "$ui_sha"
    fi
    tar -xzf "${tmp_dir}/ui-dist.tar.gz" -C "$user_ui_dir"
    success "UI assets -> ${user_ui_dir}"

    local optional_pkg
    for optional_pkg in "agents-config.tar.gz:${user_config_dir}/agents" "modules-config.tar.gz:${user_config_dir}/modules"; do
        local pkg_name="${optional_pkg%%:*}"
        local pkg_dest="${optional_pkg#*:}"
        if curl -L --fail --silent "${release_url}/${pkg_name}" -o "${tmp_dir}/${pkg_name}" 2>/dev/null; then
            local pkg_sha=""
            pkg_sha=$(curl -L --fail --silent "${release_url}/${pkg_name}.sha256" | awk '{print $1}' || true)
            if [[ -n "$pkg_sha" ]]; then
                verify_sha256 "${tmp_dir}/${pkg_name}" "$pkg_sha"
            fi
            tar -xzf "${tmp_dir}/${pkg_name}" -C "$pkg_dest"
        fi
    done

    if [[ ! -f "$user_env_file" ]]; then
        cat > "$user_env_file" <<EOF
AEGIS_DATA_DIR=${user_data_dir}
UI_DIST_PATH=${user_ui_dir}
AEGIS_AGENTS_CONFIG_DIR=${user_config_dir}/agents
AEGIS_MODULES_DIR=${user_config_dir}/modules
AEGIS_HTTP_PORT=${AEGIS_HTTP_PORT}
ANK_HTTP_PORT=${AEGIS_HTTP_PORT}
AEGIS_MODEL_PROFILE=${INFERENCE_PROFILE}
DEFAULT_MODEL_PREF=CloudOnly
EOF
        if command -v openssl >/dev/null 2>&1; then
            printf 'AEGIS_ROOT_KEY=%s\n' "$(openssl rand -hex 32)" >> "$user_env_file"
        fi
        chmod 600 "$user_env_file"
        success "Config written -> ${user_env_file}"
    else
        warn "Existing ${user_env_file} preserved."
    fi

    cat > "${user_bin_dir}/aegis" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
ENV_FILE="${HOME}/.config/aegis/aegis.env"
DATA_DIR="${HOME}/.local/share/aegis"
BIN="${HOME}/.local/bin/ank-server"
PID_FILE="${DATA_DIR}/ank-server.pid"
LOG_OUT="${DATA_DIR}/logs/ank-server.log"

mkdir -p "${DATA_DIR}/logs"
if [[ -f "$ENV_FILE" ]]; then
    set -a
    # shellcheck disable=SC1090
    source "$ENV_FILE"
    set +a
fi
PORT="${AEGIS_HTTP_PORT:-8000}"

is_running() {
    [[ -f "$PID_FILE" ]] || return 1
    local pid
    pid=$(cat "$PID_FILE" 2>/dev/null || true)
    [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null
}

case "${1:-status}" in
    start)
        if is_running; then
            echo "Aegis is already running (PID $(cat "$PID_FILE")) at http://localhost:${PORT}"
            exit 0
        fi
        nohup "$BIN" >> "$LOG_OUT" 2>&1 &
        echo $! > "$PID_FILE"
        echo "Aegis started (PID $!) -> http://localhost:${PORT}"
        ;;
    stop)
        if is_running; then
            kill "$(cat "$PID_FILE")" 2>/dev/null || true
            rm -f "$PID_FILE"
            echo "Aegis stopped."
        else
            rm -f "$PID_FILE"
            echo "Aegis is not running."
        fi
        ;;
    restart)
        "$0" stop
        sleep 1
        "$0" start
        ;;
    status)
        if is_running; then
            echo "Aegis is running (PID $(cat "$PID_FILE")) -> http://localhost:${PORT}"
            curl -fsS "http://127.0.0.1:${PORT}/health" 2>/dev/null || true
            echo ""
        else
            echo "Aegis is stopped."
            exit 1
        fi
        ;;
    logs)
        tail -n "${2:-100}" -f "$LOG_OUT"
        ;;
    version)
        "$BIN" --version
        ;;
    doctor)
        JSON_MODE="false"
        if [[ "${2:-}" == "--json" ]]; then
            JSON_MODE="true"
        fi
        CPU_CORES=1
        if command -v nproc >/dev/null 2>&1; then
            CPU_CORES=$(nproc)
        elif command -v sysctl >/dev/null 2>&1; then
            CPU_CORES=$(sysctl -n hw.ncpu 2>/dev/null || echo 1)
        fi
        RAM_GB=0
        if command -v free >/dev/null 2>&1; then
            RAM_GB=$(free -g | awk '/^Mem:/{print $2}' || echo 0)
        elif command -v sysctl >/dev/null 2>&1; then
            MEM_BYTES=$(sysctl -n hw.memsize 2>/dev/null || echo 0)
            RAM_GB=$(( MEM_BYTES / 1024 / 1024 / 1024 ))
        fi
        GPU_INFO="none"
        if command -v nvidia-smi >/dev/null 2>&1 && nvidia-smi >/dev/null 2>&1; then
            GPU_INFO=$(nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null | head -n 1 || echo "NVIDIA GPU")
        elif [[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "arm64" ]]; then
            GPU_INFO="Apple Silicon (Metal)"
        fi
        REC="CloudOnly (free-tier key pool)"
        if [[ "$GPU_INFO" != "none" || "$RAM_GB" -ge 16 ]]; then
            REC="Hybrid or LocalOnly (local models + free-tier cloud failover)"
        elif [[ "$RAM_GB" -ge 8 ]]; then
            REC="Hybrid (7B Q4 local + free-tier cloud failover)"
        fi
        API_OK="false"
        curl -fsS --max-time 2 "http://127.0.0.1:${PORT}/health" >/dev/null 2>&1 && API_OK="true"
        OLLAMA_UP="false"; LMSTUDIO_UP="false"; LLAMACPP_UP="false"
        curl -fsS --max-time 1 "http://127.0.0.1:11434/v1/models" >/dev/null 2>&1 && OLLAMA_UP="true"
        curl -fsS --max-time 1 "http://127.0.0.1:1234/v1/models" >/dev/null 2>&1 && LMSTUDIO_UP="true"
        curl -fsS --max-time 1 "http://127.0.0.1:8080/v1/models" >/dev/null 2>&1 && LLAMACPP_UP="true"
        if [[ "$JSON_MODE" == "true" ]]; then
            printf '{"mode":"user","port":%s,"api_healthy":%s,"cpu_cores":%s,"ram_gb":%s,"gpu":"%s","recommended_mode":"%s","local_runtimes":{"ollama":%s,"lm_studio":%s,"llama_cpp_or_mlx":%s}}\n' \
                "$PORT" "$API_OK" "$CPU_CORES" "$RAM_GB" "$GPU_INFO" "$REC" "$OLLAMA_UP" "$LMSTUDIO_UP" "$LLAMACPP_UP"
        else
            echo "--- Aegis OS Doctor (user mode) ---"
            echo "  API healthy:     ${API_OK} (http://127.0.0.1:${PORT}/health)"
            echo "  Hardware:        ${CPU_CORES} CPU cores | ${RAM_GB} GB RAM | GPU: ${GPU_INFO}"
            echo "  Local runtimes:  Ollama=${OLLAMA_UP} | LM Studio=${LMSTUDIO_UP} | llama.cpp/MLX=${LLAMACPP_UP}"
            echo "  Recommended:     ${REC}"
        fi
        ;;
    *)
        echo "Usage: aegis {start|stop|restart|status|doctor [--json]|logs [N]|version}"
        ;;
esac
EOF
    chmod +x "${user_bin_dir}/aegis"
    success "User CLI installed -> ${user_bin_dir}/aegis"

    "${user_bin_dir}/aegis" restart >/dev/null 2>&1 || "${user_bin_dir}/aegis" start

    log "Waiting for Aegis to initialize (max 30s)..."
    local attempts=0
    local ready="false"
    while [[ $attempts -lt 15 ]]; do
        if curl -s "http://127.0.0.1:${AEGIS_HTTP_PORT}/health" 2>/dev/null | grep -q "Online"; then
            ready="true"
            break
        fi
        sleep 2
        attempts=$((attempts + 1))
    done

    echo ""
    echo -e "${GREEN}################################################################${NC}"
    echo -e "${GREEN}#        AEGIS OS — USER-MODE INSTALLATION COMPLETE            #${NC}"
    echo -e "${GREEN}################################################################${NC}"
    echo ""
    if [[ "$ready" == "true" ]]; then
        echo -e "  Status:    ${GREEN}Online${NC}"
    else
        echo -e "  Status:    ${YELLOW}Starting (check: ${user_bin_dir}/aegis logs)${NC}"
    fi
    echo -e "  Open URL:  ${CYAN}http://localhost:${AEGIS_HTTP_PORT}${NC}"
    echo -e "  Config:    ${user_env_file}"
    echo -e "  Data:      ${user_data_dir}"
    echo -e "  Logs:      ${user_data_dir}/logs/ank-server.log"
    echo ""
    case ":${PATH}:" in
        *":${user_bin_dir}:"*) ;;
        *) echo -e "  ${YELLOW}Add to PATH:${NC} export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
    esac
    echo -e "  Manage:    ${CYAN}aegis status | aegis logs | aegis stop | aegis restart${NC}"
    echo -e "${GREEN}################################################################${NC}"
}

print_dry_run_plan() {
    local arch_detected
    case "$(uname -m)" in
        x86_64|amd64)  arch_detected="x86_64" ;;
        aarch64|arm64) arch_detected="arm64" ;;
        *)             arch_detected="$(uname -m)" ;;
    esac

    local resolved_tag
    resolved_tag=$(resolve_release_candidates | head -n 1)
    [[ -z "$resolved_tag" ]] && resolved_tag="nightly"

    local candidate_port="8000"
    local p
    for p in 8000 8080 8090; do
        if ! is_port_in_use "$p"; then
            candidate_port="$p"
            break
        fi
    done

    local base_url="https://github.com/${GITHUB_ORG}/${GITHUB_REPO}/releases/download/${resolved_tag}"
    local server_pkg="ank-server-linux-${arch_detected}.tar.gz"
    [[ "$OS_TYPE" == "macos" ]] && server_pkg="ank-server-macos-${arch_detected}.zip"

    echo -e "${YELLOW}[DRY RUN] No changes will be made to this system.${NC}"
    echo ""
    echo "  Platform:       ${OS_TYPE} / ${arch_detected}"
    if [[ "$USER_INSTALL" == "true" ]]; then
        echo "  Install mode:   user-mode (no sudo, ~/.local/bin)"
        echo "  Release tag:    ${resolved_tag}"
        echo "  HTTP port:      ${candidate_port} (read-only probe)"
        echo ""
        echo "  Planned directories:"
        echo "    Binary dir:   ${HOME}/.local/bin"
        echo "    Config dir:   ${HOME}/.config/aegis"
        echo "    Data dir:     ${HOME}/.local/share/aegis"
        echo "    UI dist:      ${HOME}/.local/share/aegis/ui"
    else
        local mode_label="native (systemd)"
        [[ "$INSTALL_MODE" == "2" ]] && mode_label="docker"
        echo "  Install mode:   ${mode_label}"
        echo "  Release tag:    ${resolved_tag}"
        echo "  HTTP port:      ${candidate_port} (read-only probe)"
        echo ""
        echo "  Planned directories:"
        echo "    Config dir:   ${CONFIG_DIR}  (env: ${ENV_FILE})"
        echo "    Binary dir:   ${BIN_DIR}"
        echo "    Data dir:     ${DATA_DIR}"
        echo "    UI dist:      ${UI_DIST_PATH}"
        echo "    Install root: ${INSTALL_ROOT}"
        echo "    Log file:     ${LOG_FILE}"
    fi
    echo ""
    echo "  Planned downloads:"
    echo "    Server:       ${base_url}/${server_pkg}"
    echo "    UI bundle:    ${base_url}/ui-dist.tar.gz"
    echo ""
    echo "  Run without --dry-run to perform the installation."
}

# --- Main ---
detect_os

if [[ "$DRY_RUN" == "true" ]]; then
    print_banner
    print_dry_run_plan
    exit 0
fi

if [[ "$USER_INSTALL" == "true" ]]; then
    install_user_mode
    exit 0
fi

check_root
detect_arch
run_system_audit
show_main_menu
show_inference_profile_menu
install_dependencies

if [[ "$INSTALL_MODE" == "1" ]]; then
    install_native
    wait_and_show
else
    install_docker
    wait_and_show
fi
