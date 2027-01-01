@echo off
setlocal EnableExtensions
title Aegis Agent Sandbox
cd /d "%~dp0.."
set PYTHONIOENCODING=utf-8

echo ========================================================
echo   Aegis Agent Sandbox ^& Server Web de Prueba
echo ========================================================
echo.

if /I "%~1"=="--diag" (
    python tools\agent_sandbox\launch_web_server.py %*
    exit /b %ERRORLEVEL%
)

if /I "%~1"=="--stop" (
    python tools\agent_sandbox\launch_web_server.py %*
    exit /b %ERRORLEVEL%
)

if /I "%~1"=="--ui" (
    python tools\agent_sandbox\launch_web_server.py --open %*
    exit /b %ERRORLEVEL%
)

if /I "%~1"=="--live" (
    python tools\agent_sandbox\launch_web_server.py --live --open %*
    exit /b %ERRORLEVEL%
)

python tools\agent_sandbox\launch_web_server.py %*
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo Ocurrio un error al iniciar el server web de prueba.
    pause
    exit /b %ERRORLEVEL%
)

if /I "%~1"=="--server-only" (
    echo.
    echo Modo --server-only: CLI interactiva omitida.
    exit /b 0
)

echo.
python tools\agent_sandbox\sandbox.py --interactive -v
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo Ocurrio un error al ejecutar el sandbox.
    pause
)
