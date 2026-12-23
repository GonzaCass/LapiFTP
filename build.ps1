# Compila la interfaz, el programa, el portable y el instalador en dist/.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
Push-Location web
if (-not (Test-Path node_modules)) { npm ci }
npm run build
if ($LASTEXITCODE) { throw 'Falló la interfaz.' }
Pop-Location
# Que las rutas de esta PC no queden dentro del ejecutable.
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~ --remap-path-prefix=$PSScriptRoot=."
cargo build --release
if ($LASTEXITCODE) { throw 'Falló la compilación.' }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\lapiftp.exe "dist\LapiFTP-$version-portable-windows-x64.exe" -Force
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Falta Inno Setup 6.' }
& $iscc /Q "/DMyAppVersion=$version" installer\LapiFTP.iss
if ($LASTEXITCODE) { throw 'Falló el instalador.' }
Get-ChildItem dist
