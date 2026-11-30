# CORE-426 / QA-11: habilita el puerto 8090 del sandbox para la red local.
# Ejecutar este script y ACEPTAR el aviso de UAC (requiere permisos de Administrador).

$ruleName = 'Aegis Sandbox 8090 (LAN)'

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-IsAdmin)) {
    Write-Host 'Solicitando permisos de Administrador (UAC)...' -ForegroundColor Yellow
    $scriptPath = $MyInvocation.MyCommand.Path
    Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$scriptPath`"") -Verb RunAs
    exit
}

$existing = Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue
if ($existing) {
    if (-not $existing.Enabled) {
        Enable-NetFirewallRule -DisplayName $ruleName
        Write-Host "Regla existente habilitada: $ruleName" -ForegroundColor Green
    } else {
        Write-Host "La regla ya existe y esta habilitada: $ruleName" -ForegroundColor Green
    }
} else {
    New-NetFirewallRule -DisplayName $ruleName -Direction Inbound -Protocol TCP -LocalPort 8090 -Action Allow -Profile Private | Out-Null
    Write-Host "Regla creada: $ruleName" -ForegroundColor Green
}

Get-NetFirewallRule -DisplayName $ruleName |
    Select-Object DisplayName, Enabled, Direction, Action, Profile |
    Format-List

Write-Host 'Verificá desde el celular: http://192.168.1.8:8090/health' -ForegroundColor Cyan
