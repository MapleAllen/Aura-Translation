#Requires -Version 7.4
# Stable releases only. The hosted Windows Server image may lack App Installer.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$WingetDirectory,
    [Parameter(Mandatory)][string]$ScoopManifest
)
$ErrorActionPreference = 'Stop'

function Test-AuraManifest([string]$Data, [uri]$Schema) {
    # Both URLs use immutable upstream commits. Do not follow external $refs.
    $response = Invoke-WebRequest -Uri $Schema -MaximumRetryCount 2 -TimeoutSec 30
    $text = if ($response.Content -is [byte[]]) { [Text.Encoding]::UTF8.GetString($response.Content) } else { $response.Content }
    if (!(Test-Json -Json $Data -Schema $text)) { throw "Manifest failed validation against $Schema." }
}

$winget = @(Get-ChildItem -LiteralPath $WingetDirectory -File -Filter '*.yaml')
if ($winget.Count -ne 4) { throw 'Expected four WinGet manifests.' }
if (Get-Command winget.exe -CommandType Application -ErrorAction SilentlyContinue) {
    winget.exe validate --manifest $WingetDirectory --disable-interactivity
    if ($LASTEXITCODE) { throw 'WinGet validation failed.' }
} else {
    # Use Ruby's standard safe YAML loader on windows-2025, then validate each
    # document against the corresponding Microsoft manifest schema.
    $base = 'https://raw.githubusercontent.com/microsoft/winget-cli/3cd30920bb9b603bf350f92ec8578a9be9d68543/schemas/JSON/manifests/v1.10.0'
    foreach ($file in $winget) {
        $json = ruby -rjson -ryaml -e 'puts JSON.generate(YAML.safe_load_file(ARGV[0]))' $file.FullName
        if ($LASTEXITCODE) { throw 'Unable to parse WinGet YAML.' }
        $type = ($json | ConvertFrom-Json).ManifestType
        if ($type -cnotin @('installer','defaultLocale','version','locale')) { throw 'Unexpected WinGet manifest type.' }
        Test-AuraManifest $json "$base/manifest.$type.1.10.0.json"
    }
}
$scoopSchema = 'https://raw.githubusercontent.com/ScoopInstaller/Scoop/fdd8f6a77e42e9650a53b0a6f033b92f263e6dc5/schema.json'
Test-AuraManifest (Get-Content -LiteralPath $ScoopManifest -Raw) $scoopSchema
Write-Host 'Validated four WinGet documents and the Scoop manifest.'
