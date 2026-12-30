# Firma ejecutables con Azure Artifact Signing y les pone sello de tiempo.
# Antes: `az login`, `winget install -e --id Microsoft.Azure.ArtifactSigningClientTools`
# y la cuenta y el perfil en deploy/firma.json (no se versiona).
#
# Compilar firmando:  npm run tauri build -- --config src-tauri/tauri.firma.conf.json
# (Tauri llama a este script con cada fichero.)

param([Parameter(Mandatory)][string[]]$Files)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$config = "$root\deploy\firma.json"
if (-not (Test-Path $config)) { throw "Falta $config (Endpoint, CodeSigningAccountName, CertificateProfileName)." }
$library = "$env:LOCALAPPDATA\Microsoft\MicrosoftArtifactSigningClientTools\Azure.CodeSigning.Dlib.dll"
if (-not (Test-Path $library)) {
    throw 'Faltan las herramientas: winget install -e --id Microsoft.Azure.ArtifactSigningClientTools'
}
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $signtool) { throw 'Falta SignTool (Windows SDK).' }

& $signtool.FullName sign /fd SHA256 /tr 'http://timestamp.acs.microsoft.com' /td SHA256 `
    /dlib $library /dmdf $config $Files
if ($LASTEXITCODE) { throw 'No se ha podido firmar.' }

# Se comprueba lo firmado, no solo que la orden haya terminado bien.
& $signtool.FullName verify /pa $Files
if ($LASTEXITCODE) { throw 'La firma no es válida.' }
