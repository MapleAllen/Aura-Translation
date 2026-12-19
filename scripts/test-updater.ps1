#Requires -Version 7.2
# Never load production signing material in this smoke test.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cli = "$root/node_modules/@tauri-apps/cli/tauri.js"
$verify = "$root/src-tauri/target/debug/examples/verify_update.exe"
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) {
    throw 'Use an environment without release secrets for the smoke test.'
}
$temp = [IO.Directory]::CreateTempSubdirectory('aura-signer-').FullName
try {
    $key = Join-Path $temp 'test.key'
    $file = Join-Path $temp 'fixture.bin'
    $version = (Get-Content -LiteralPath "$root/package.json" -Raw | ConvertFrom-Json).version
    'Temporary Aura update verification fixture' | Set-Content -LiteralPath $file
    & node $cli signer generate --ci -w $key -p 'fixture-only' | Out-Null
    if ($LASTEXITCODE) { throw 'Could not generate the disposable signing key.' }
    # Exercise the same non-interactive environment variables as the draft job.
    try {
        $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content -LiteralPath $key -Raw).Trim()
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = 'fixture-only'
        & node $cli signer sign --app-version $version $file | Out-Null
        if ($LASTEXITCODE) { throw 'Could not sign the fixture.' }
    } finally {
        $env:TAURI_SIGNING_PRIVATE_KEY = $null
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $null
    }
    & $verify $file "$file.sig" "$key.pub" $version
    if ($LASTEXITCODE) { throw 'The release verifier rejected a correctly signed fixture.' }
    $other = if ($version.Contains('-rc.')) { $version.Split('-')[0] } else { "$version-rc.1" }
    & $verify $file "$file.sig" "$key.pub" $other 2>$null
    if (!$LASTEXITCODE) { throw 'A different version passed verification.' }
    'Modified' | Add-Content -LiteralPath $file
    & $verify $file "$file.sig" "$key.pub" $version 2>$null
    if (!$LASTEXITCODE) { throw 'Modified bytes passed verification.' }
    Write-Output 'Temporary signature accepted. Different version and modified file rejected.'
} finally {
    foreach ($name in @('test.key','test.key.pub','fixture.bin','fixture.bin.sig')) {
        Remove-Item -LiteralPath (Join-Path $temp $name) -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $temp -Force
}
exit 0
