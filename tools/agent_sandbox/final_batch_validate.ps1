# Validación del lote final de QA (CORE-420/421..427).
# No compila el APK: eso lo hace `app/gradlew.bat assembleRelease`.
# Por decisión del usuario, cargo check/test se omiten localmente (demoran y se cuelgan):
# los ejecuta GitHub Actions. Pasá -WithCargo para forzarlos.
# Ejecutar desde la raíz del repo: powershell -ExecutionPolicy Bypass -File tools\agent_sandbox\final_batch_validate.ps1

param([switch]$WithCargo)

$ErrorActionPreference = 'Continue'
$env:PYTHONIOENCODING = 'utf-8'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$results = @()

function Step([string]$name, [string]$dir, [string]$command) {
    Write-Host "`n=== $name ===" -ForegroundColor Cyan
    Push-Location $dir
    try {
        Invoke-Expression $command
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($null -eq $code) { $code = 0 }
    $results += [PSCustomObject]@{ Paso = $name; ExitCode = $code }
    if ($code -ne 0) { Write-Host "FALLÓ: $name (exit $code)" -ForegroundColor Red }
}

Step 'Anti-drift de gobernanza' $repo 'python tools/sync_tickets_master.py --report'
if ($WithCargo) {
    Step 'cargo check --workspace' $repo 'cargo check --workspace'
    Step 'cargo test --workspace' $repo 'cargo test --workspace'
} else {
    Write-Host "`n=== cargo check/test: OMITIDOS (GitHub Actions los ejecuta) ===" -ForegroundColor Yellow
}
Step 'TypeScript shell/ui' (Join-Path $repo 'shell\ui') 'npx tsc --noEmit'
# `vmThreads` evita el timeout de workers forks bajo carga (ver CORE-425/427).
Step 'Vitest shell/ui' (Join-Path $repo 'shell\ui') 'npx vitest run --pool=vmThreads'

$appDir = Join-Path $repo 'app'
if (Test-Path (Join-Path $appDir 'node_modules')) {
    Step 'TypeScript app' $appDir 'npx tsc --noEmit'
} else {
    Write-Host "`n=== TypeScript app: SKIP (app/node_modules ausente) ===" -ForegroundColor Yellow
}

try {
    $health = Invoke-RestMethod -Uri 'http://127.0.0.1:8090/health' -TimeoutSec 6
    Write-Host "`n=== Sandbox health: $($health.status) ===" -ForegroundColor Green
} catch {
    Write-Host "`n=== Sandbox health: NO DISPONIBLE ===" -ForegroundColor Red
}

# Informativo: solo existe después de reiniciar con el binario que incluye CORE-425.
try {
    $apk = Invoke-RestMethod -Uri 'http://127.0.0.1:8090/api/system/apk/status' -TimeoutSec 6
    Write-Host "`n=== APK local: available=$($apk.available) bytes=$($apk.bytes) ===" -ForegroundColor Green
} catch {
    Write-Host "`n=== APK local: endpoint aún no activo (reiniciar sandbox) ===" -ForegroundColor Yellow
}

Write-Host "`n=== RESUMEN ===" -ForegroundColor Cyan
$results | Format-Table -AutoSize
$bad = @($results | Where-Object { $_.ExitCode -ne 0 })
if ($bad.Count -gt 0) { exit 1 }
Write-Host 'TODO EN VERDE' -ForegroundColor Green
