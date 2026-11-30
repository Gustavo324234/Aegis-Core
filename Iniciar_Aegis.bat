@echo off
setlocal EnableExtensions EnableDelayedExpansion

title Aegis OS — Inicio Rapido (1 Clic)
echo ============================================================
echo   AEGIS OS — Arranque Local en 1 Clic
echo ============================================================
echo.

set "ROOT_DIR=%~dp0"
if "%ROOT_DIR:~-1%"=="\" set "ROOT_DIR=%ROOT_DIR:~0,-1%"

set "BIN_PATH="
if exist "%ROOT_DIR%\ank-server.exe" set "BIN_PATH=%ROOT_DIR%\ank-server.exe"
if not defined BIN_PATH if exist "%ROOT_DIR%\bin\ank-server.exe" set "BIN_PATH=%ROOT_DIR%\bin\ank-server.exe"
if not defined BIN_PATH if exist "%ROOT_DIR%\target\release\ank-server.exe" set "BIN_PATH=%ROOT_DIR%\target\release\ank-server.exe"
if not defined BIN_PATH if exist "%ROOT_DIR%\target\debug\ank-server.exe" set "BIN_PATH=%ROOT_DIR%\target\debug\ank-server.exe"

if not defined BIN_PATH (
    echo [ERROR] No se encontro ank-server.exe en esta carpeta ni en target\.
    echo Descarga el paquete compilado o ejecuta cargo build -p ank-server --features embed-ui.
    pause
    exit /b 1
)

set "DATA_DIR=%LOCALAPPDATA%\Aegis"
if not exist "%DATA_DIR%" mkdir "%DATA_DIR%"
if not exist "%DATA_DIR%\logs" mkdir "%DATA_DIR%\logs"
if not exist "%DATA_DIR%\users" mkdir "%DATA_DIR%\users"

set "ENV_FILE=%DATA_DIR%\aegis.env"

for /f "usebackq delims=" %%P in (`powershell -NoProfile -Command "$p=8000; foreach($c in 8000,8080,8090){ try{ $l=[System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback,$c); $l.Start(); $l.Stop(); $p=$c; break }catch{} }; Write-Output $p"`) do set "AEGIS_PORT=%%P"
if not defined AEGIS_PORT set "AEGIS_PORT=8000"

if not exist "%ENV_FILE%" (
    echo [1/3] Generando enclave local en %DATA_DIR%...
    for /f "usebackq delims=" %%K in (`powershell -NoProfile -Command "$b=New-Object byte[] 32; [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b); -join ($b | ForEach-Object { $_.ToString('x2') })"`) do set "ROOT_KEY=%%K"
    set "DATA_DIR_FWD=%DATA_DIR:\=/%"
    set "ROOT_FWD=%ROOT_DIR:\=/%"
    (
        echo AEGIS_ROOT_KEY=!ROOT_KEY!
        echo AEGIS_DATA_DIR=!DATA_DIR_FWD!
        echo AEGIS_HTTP_PORT=%AEGIS_PORT%
        echo ANK_HTTP_PORT=%AEGIS_PORT%
        echo ANK_HOST=127.0.0.1
        echo AEGIS_MODEL_PROFILE=recommended
        echo DEFAULT_MODEL_PREF=HybridSmart
        echo AEGIS_AGENTS_CONFIG_DIR=!ROOT_FWD!/kernel/config/agents
        echo AEGIS_MODULES_DIR=!ROOT_FWD!/kernel/modules
    ) > "%ENV_FILE%"
) else (
    for /f "usebackq delims=" %%P in (`powershell -NoProfile -Command "$line = Get-Content '%ENV_FILE%' | Where-Object { $_ -match '^(AEGIS_HTTP_PORT|ANK_HTTP_PORT)=' } | Select-Object -First 1; if($line){ $line.Split('=')[1].Trim([char]34).Trim() }"`) do (
        if not "%%P"=="" set "AEGIS_PORT=%%P"
    )
)

set "AEGIS_ENV_FILE=%ENV_FILE%"
set "AEGIS_DATA_DIR=%DATA_DIR%"
for /f "usebackq tokens=1,* delims==" %%A in ("%ENV_FILE%") do (
    if not "%%A"=="" if not "%%A:~0,1%"=="#" set "%%A=%%~B"
)

powershell -NoProfile -Command "try { $r = Invoke-WebRequest -Uri 'http://127.0.0.1:%AEGIS_PORT%/health' -UseBasicParsing -TimeoutSec 2; if ($r.Content -match 'Online') { exit 0 } else { exit 1 } } catch { exit 1 }"
if errorlevel 1 (
    echo [2/3] Iniciando Aegis OS en http://localhost:%AEGIS_PORT% ...
    start "Aegis OS Kernel" /min "%BIN_PATH%"
    powershell -NoProfile -Command "for($i=0;$i -lt 25;$i++){ Start-Sleep -Seconds 1; try{ $r=Invoke-WebRequest -Uri 'http://127.0.0.1:%AEGIS_PORT%/health' -UseBasicParsing -TimeoutSec 2; if($r.Content -match 'Online'){ exit 0 } }catch{} }; exit 1"
) else (
    echo [2/3] Aegis OS ya se encuentra activo en http://localhost:%AEGIS_PORT%.
)

echo [3/3] Abriendo navegador...
start "" "http://localhost:%AEGIS_PORT%"
echo Listo. Podes minimizar la ventana del servidor o cerrarla cuando termines.
endlocal
