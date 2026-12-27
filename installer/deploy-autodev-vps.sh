#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
COMPOSE_FILE="${REPO_ROOT}/installer/docker-compose.autodev.yml"
ENV_FILE="${REPO_ROOT}/.env.autodev"

cd "$REPO_ROOT"

# 1. Verify Docker and Compose v2 are installed.
if ! command -v docker >/dev/null 2>&1; then
  echo "Error: Docker is not installed. Please install Docker Engine first." >&2
  exit 1
fi

if ! docker compose version >/dev/null 2>&1; then
  echo "Error: Docker Compose v2 ('docker compose') is required." >&2
  exit 1
fi

# 2. Create .env.autodev template if missing and exit cleanly for user configuration.
if [ ! -f "$ENV_FILE" ]; then
  cat <<'EOF' > "$ENV_FILE"
# Aegis 24/7 AutoDev VPS configuration
# Fill in the required values below, then re-run:
#   bash installer/deploy-autodev-vps.sh

# Required: master encryption key (e.g. generate with: openssl rand -hex 32)
AEGIS_ROOT_KEY=CHANGE_ME_GENERATE_WITH_OPENSSL_RAND_HEX_32

# Required: GitHub token with repo scope (pushes ONLY to AEGIS_AUTODEV_BRANCH, never main)
GITHUB_TOKEN=CHANGE_ME_GITHUB_TOKEN

# Optional repository settings
AEGIS_AUTODEV_REPO_URL=https://github.com/Gustavo324234/Aegis-Core.git
AEGIS_AUTODEV_BRANCH=aegis/autodev

# Required: configure at least ONE LLM provider API key
OPENROUTER_API_KEY=
GROQ_API_KEY=
GEMINI_API_KEY=
ANTHROPIC_API_KEY=
OPENAI_API_KEY=
EOF
  chmod 600 "$ENV_FILE"
  echo "Created ${ENV_FILE}."
  echo "Please fill in AEGIS_ROOT_KEY, GITHUB_TOKEN, and at least one LLM API key,"
  echo "then re-run: bash installer/deploy-autodev-vps.sh"
  exit 0
fi

# Load variables literally (without executing shell code) to construct the compare URL and run basic checks.
while IFS= read -r raw_line || [ -n "$raw_line" ]; do
  line="${raw_line%$'\r'}"
  case "$line" in
    ""|\#*) continue ;;
  esac
  if [[ "$line" == *=* ]]; then
    key="${line%%=*}"
    val="${line#*=}"
    if [[ "$key" =~ ^[A-Z_][A-Z0-9_]*$ ]]; then
      if [[ "$val" =~ ^\"(.*)\"$ ]] || [[ "$val" =~ ^\'(.*)\'$ ]]; then
        val="${BASH_REMATCH[1]}"
      fi
      export "${key}=${val}"
    fi
  fi
done < "$ENV_FILE"

AUTODEV_BRANCH="${AEGIS_AUTODEV_BRANCH:-aegis/autodev}"
REPO_URL="${AEGIS_AUTODEV_REPO_URL:-https://github.com/Gustavo324234/Aegis-Core.git}"

if [ "$AUTODEV_BRANCH" = "main" ] || [ "$AUTODEV_BRANCH" = "master" ]; then
  echo "Error: Refusing to run AutoDev on protected branch '${AUTODEV_BRANCH}'." >&2
  exit 1
fi

if [ -z "${AEGIS_ROOT_KEY:-}" ] || [ "${AEGIS_ROOT_KEY}" = "CHANGE_ME_GENERATE_WITH_OPENSSL_RAND_HEX_32" ]; then
  echo "Error: Please set a real AEGIS_ROOT_KEY in ${ENV_FILE}." >&2
  exit 1
fi

if [ -z "${GITHUB_TOKEN:-}" ] || [ "${GITHUB_TOKEN}" = "CHANGE_ME_GITHUB_TOKEN" ]; then
  echo "Error: Please set a real GITHUB_TOKEN in ${ENV_FILE}." >&2
  exit 1
fi

if [ -z "${OPENROUTER_API_KEY:-}${GROQ_API_KEY:-}${GEMINI_API_KEY:-}${ANTHROPIC_API_KEY:-}${OPENAI_API_KEY:-}" ]; then
  echo "Error: Please configure at least one LLM API key in ${ENV_FILE}." >&2
  exit 1
fi

# 3. Build and start the 24/7 AutoDev service.
echo "[deploy] Starting aegis-autodev stack..."
docker compose -f "$COMPOSE_FILE" --env-file "$ENV_FILE" up -d --build

# 4. Print container health status.
echo ""
echo "[deploy] Service status:"
docker compose -f "$COMPOSE_FILE" --env-file "$ENV_FILE" ps

# Derive owner/repo from AEGIS_AUTODEV_REPO_URL (supports https://github.com/owner/repo[.git]).
SLUG="$(echo "$REPO_URL" | sed -E 's#^https?://github\.com/##; s#\.git$##; s#/$##')"
if [ -z "$SLUG" ] || [ "$SLUG" = "$REPO_URL" ]; then
  SLUG="Gustavo324234/Aegis-Core"
fi

echo ""
echo "[deploy] Access the server locally via SSH tunnel:"
echo "  ssh -L 8000:127.0.0.1:8000 <user>@<vps-host>"
echo ""
echo "[deploy] Inspect and promote verified AutoDev changes via GitHub Compare:"
echo "  https://github.com/${SLUG}/compare/main...${AUTODEV_BRANCH}?expand=1"
