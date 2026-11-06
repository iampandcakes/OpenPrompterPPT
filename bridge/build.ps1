# Builds the PowerPoint bridge and puts it where Tauri expects it.
#
# Run it from the project folder with:
#   powershell -ExecutionPolicy Bypass -File bridge\build.ps1
#
# Close the teleprompter app first. A running bridge locks its file.

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root "bridge\ppt-bridge.cs"
$binDir = Join-Path $root "src-tauri\binaries"
$exe = Join-Path $binDir "ppt-bridge-x86_64-pc-windows-msvc.exe"
$devFolder = Join-Path $root "src-tauri\target\debug"
$csc = Join-Path $env:WINDIR "Microsoft.NET\Framework64\v4.0.30319\csc.exe"

# A running bridge locks its file, so stop any that are left over.
Get-Process -Name "ppt-bridge*" -ErrorAction SilentlyContinue | Stop-Process -Force

New-Item -ItemType Directory -Force -Path $binDir | Out-Null

& $csc /nologo /target:exe /optimize /reference:Microsoft.CSharp.dll "/out:$exe" $source
if ($LASTEXITCODE -ne 0) {
    throw "The bridge failed to compile. See the messages above."
}

# In dev mode the app runs its own copy of the bridge, so update that too.
if (Test-Path $devFolder) {
    Copy-Item $exe (Join-Path $devFolder "ppt-bridge.exe") -Force
}

Write-Host "Bridge built and copied."
