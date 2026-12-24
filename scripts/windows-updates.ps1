#Requires -Version 7.2
# The production entrypoint validates the Authenticode chain, subjects, RFC 3161
# timestamps and extracted bytes before passing the configured updater key here.
function New-AuraUpdateAssets {
    param(
        [Parameter(Mandatory)][string]$Work,
        [Parameter(Mandatory)][string]$Version,
        [Parameter(Mandatory)][string]$Notes,
        [Parameter(Mandatory)][string]$Output,
        [Parameter(Mandatory)][string]$PublicKey,
        [Parameter(Mandatory)][string]$Key,
        [Parameter(Mandatory)][string]$Password
    )
    $root = Split-Path $PSScriptRoot
    $cli = "$root/node_modules/@tauri-apps/cli/tauri.js"
    $verifier = "$root/src-tauri/target/debug/examples/verify_update.exe"
    if (!(Test-Path -LiteralPath $verifier -PathType Leaf)) { throw 'The verify_update executable is missing.' }
    $final = Join-Path $Output "v$Version"
    if (Test-Path -LiteralPath $final) { throw 'Release output already exists. Archive it before retrying.' }
    $ready = (New-Item -ItemType Directory -Path "$Work/ready").FullName
    $pub = "$Work/updater.pub"
    $PublicKey | Set-Content -LiteralPath $pub -Encoding ascii
    $manifest = [ordered]@{
        version = $Version
        notes = $Notes
        pub_date = [DateTimeOffset]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
        platforms = [ordered]@{}
    }
    $assets = @('latest.json')
    # Finish both copies and check against the final installer payloads before
    # using the Minisign key for either architecture.
    foreach ($arch in $AuraTargets.Keys) {
        $stem = "Aura-Translation_${Version}_$arch"
        $app = "$stem-scoop.exe"
        $name = "$stem-setup.exe"
        [IO.File]::Copy("$Work/signed/apps/$arch/aura-translation.exe", "$ready/$app")
        [IO.File]::Copy("$Work/signed/installers/$name", "$ready/$name")
        if ((Get-FileHash -LiteralPath "$ready/$app").Hash -cne (Get-FileHash -LiteralPath "$Work/verified/$arch/aura-translation.exe").Hash -or
            (Get-FileHash -LiteralPath "$ready/$name").Hash -cne (Get-FileHash -LiteralPath "$Work/signed/installers/$name").Hash) {
            throw 'Final payload or installer copy changed.'
        }
        $assets += @($app, $name, "$name.sig")
    }
    foreach ($arch in $AuraTargets.Keys) {
        $name = "Aura-Translation_${Version}_${arch}-setup.exe"
        $file = Join-Path $ready $name
        try {
            $env:TAURI_SIGNING_PRIVATE_KEY = $Key
            $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $Password
            & node $cli signer sign --app-version $Version $file | Out-Null
            if ($LASTEXITCODE) { throw 'Updater signing failed.' }
        } finally {
            $env:TAURI_SIGNING_PRIVATE_KEY = $null
            $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $null
        }
        & $verifier $file "$file.sig" $pub $Version
        if ($LASTEXITCODE) { throw 'Updater signature, version or tamper check failed.' }
        $manifest.platforms[$AuraTargets[$arch].platform] = [ordered]@{
            url = "https://github.com/MapleAllen/Aura-Translation/releases/download/v$Version/$name"
            signature = (Get-Content -LiteralPath "$file.sig" -Raw).Trim()
        }
    }
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath "$ready/latest.json" -Encoding utf8NoBOM
    $hashes = foreach ($asset in $assets) {
        (Get-FileHash -LiteralPath "$ready/$asset" -Algorithm SHA256).Hash.ToLowerInvariant() + "  $asset"
    }
    $hashes | Set-Content -LiteralPath "$ready/SHA256SUMS.txt" -Encoding ascii
    Assert-AuraFiles $ready ($assets + 'SHA256SUMS.txt')
    $outputPath = (Resolve-Path -LiteralPath $Output).Path
    if ((Split-Path ([IO.Path]::GetFullPath($final))) -ne $outputPath -or
        (Split-Path $ready) -ne (Resolve-Path -LiteralPath $Work).Path) { throw 'Unexpected release output path.' }
    [IO.Directory]::Move($ready, $final)
    Write-Output $final
}
