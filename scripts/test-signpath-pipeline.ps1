#Requires -Version 7.2
# Run after the two unsigned builds (which provision the Tauri NSIS tools)
# and cargo build --locked --example verify_update. No production key, remote
# signing service, root-store import, tag, installation or published output.
[CmdletBinding()]
param([string]$Schema, [string]$ApplicationBatch)
$ErrorActionPreference = 'Stop'
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -or $env:SIGNPATH_API_TOKEN) {
    throw 'Use an environment without release credentials for this rehearsal.'
}
. "$PSScriptRoot/signpath.ps1"
. "$PSScriptRoot/windows-updates.ps1"
. "$PSScriptRoot/test-signpath-fixtures.ps1"
$root = Split-Path $PSScriptRoot
$cli = "$root/node_modules/@tauri-apps/cli/tauri.js"
$verifier = "$root/src-tauri/target/debug/examples/verify_update.exe"
$version = Get-AuraWindowsVersion
if (!(Test-Path -LiteralPath "$env:LOCALAPPDATA/tauri/NSIS/makensis.exe") -or
    !(Test-Path -LiteralPath $verifier)) { throw 'Build both architectures and verify_update before the offline test.' }
$id = [guid]::NewGuid().ToString('N')
$work = (New-Item -ItemType Directory -Path "$root/artifacts/signpath fixture-$id").FullName

function Assert-Rejected([scriptblock]$Check, [string]$Reason) {
    try { & $Check } catch {
        if ($_.Exception.Message -notmatch $Reason) { throw }
        Write-Host "PASS rejected $Reason"
        return
    }
    throw "Unexpected acceptance. Expected $Reason."
}

function Assert-FixtureSignature([string]$File) {
    $signature = Read-AuraSignedImage $File
    Assert-AuraPublisherSubject $signature.Publisher.Subject $publisher.Subject
    $status = Get-AuthenticodeSignature -LiteralPath $File
    if ($signature.Publisher.Thumbprint -ne $publisher.Thumbprint -or
        $signature.TimestampAuthority.Thumbprint -ne $tsa.Thumbprint -or
        $status.SignerCertificate.Thumbprint -ne $publisher.Thumbprint -or
        $status.Status -in @('Valid','HashMismatch','NotSigned')) {
        throw "Expected a valid signature from the untrusted disposable certificate on $File."
    }
}

function Invoke-FixtureBatch([string]$Config, [string]$Kind) {
    $source = "$work/unsigned-$Kind"
    $remote = "$work/remote-$Kind"
    $received = "$work/signed/$Kind"
    [xml]$xml = Get-Content -LiteralPath "$root/docs/signpath/$Config.xml" -Raw
    $ns = 'http://signpath.io/artifact-configuration/v1'
    if ($Schema) {
        [void]$xml.Schemas.Add($ns, (Resolve-Path -LiteralPath $Schema).Path)
        $xml.Validate($null)
    }
    $policy = $xml.DocumentElement
    $files = @($policy.'zip-file'.'pe-file')
    if ($policy.NamespaceURI -cne $ns -or $policy.parameters.parameter.name -cne 'version' -or
        $policy.parameters.parameter.required -cne 'true' -or $files.Count -ne 2 -or
        $policy.'zip-file'.ChildNodes.Count -ne 2) { throw 'Unexpected SignPath configuration.' }
    $names = foreach ($file in $files) { $file.path.Replace('${version}', $version) }
    Assert-AuraFiles $source $names
    # Mirrors upload-artifact's single ZIP root and the action's extraction.
    [IO.Compression.ZipFile]::CreateFromDirectory($source, "$work/request-$Kind.zip")
    [IO.Compression.ZipFile]::ExtractToDirectory("$work/request-$Kind.zip", $remote)
    Assert-AuraFiles $remote $names
    foreach ($file in $files) {
        $name = $file.path.Replace('${version}', $version)
        $inputFile = "$remote/$name"
        $meta = (Get-Item -LiteralPath $inputFile).VersionInfo
        if ($file.'product-name' -cne 'Aura Translation' -or $meta.ProductName -cne $file.'product-name' -or
            $file.'product-version' -cne '${version}' -or $meta.ProductVersion -cne $version -or
            $file.'file-version' -cne '${version}' -or $meta.FileVersion -cne $version -or
            $file.'authenticode-sign'.'hash-algorithm' -cne 'sha256' -or $file.ChildNodes.Count -ne 1) {
            throw "SignPath PE policy mismatch for $name."
        }
        Assert-AuraUnsigned $inputFile
        Add-AuraFixtureSignature $inputFile $pfx $tsa
    }
    [IO.Compression.ZipFile]::CreateFromDirectory($remote, "$work/response-$Kind.zip")
    [IO.Compression.ZipFile]::ExtractToDirectory("$work/response-$Kind.zip", $received)
    Assert-AuraFiles $received $names
    foreach ($name in $names) {
        Assert-AuraReturnedImage "$source/$name" "$received/$name"
        Assert-FixtureSignature "$received/$name"
    }
    Write-Host "PASS $Config ZIP round trip. Two Authenticode signatures with RFC 3161 timestamps."
}

$publisher = $tsa = $null
$previousOffline = $env:CARGO_NET_OFFLINE
try {
    $env:CARGO_NET_OFFLINE = 'true'
    New-AuraApplicationBatch $work $version
    if ($ApplicationBatch) {
        Assert-AuraFiles $ApplicationBatch @('x64/aura-translation.exe', 'arm64/aura-translation.exe')
        foreach ($arch in $AuraTargets.Keys) {
            $rebuilt = "$work/unsigned-apps/$arch/aura-translation.exe"
            $archived = "$ApplicationBatch/$arch/aura-translation.exe"
            if ((Get-FileHash -LiteralPath $rebuilt).Hash -cne (Get-FileHash -LiteralPath $archived).Hash) {
                throw "The $arch GitHub artifact differs from the checked smoke payload."
            }
        }
        Write-Host 'PASS both downloaded GitHub artifact members match the smoke installers.'
    }
    Initialize-AuraNsisProjects $work $version
    $publisher = New-AuraFixtureCertificate 'publisher' '1.3.6.1.5.5.7.3.3'
    $tsa = New-AuraFixtureCertificate 'timestamp' '1.3.6.1.5.5.7.3.8'
    $pfx = "$work/test.pfx"
    [IO.File]::WriteAllBytes($pfx, $publisher.Export('Pfx', 'fixture-only'))
    Invoke-FixtureBatch applications apps
    Assert-Rejected { Assert-AuraFiles "$work/signed/apps" @('x64/aura-translation.exe') } 'Unexpected artifact contents'
    $app = "$work/signed/apps/x64/aura-translation.exe"
    Assert-Rejected { Assert-AuraTrustedPublisher $app 2>$null } 'SignTool publisher or timestamp validation failed'
    Assert-Rejected { Assert-AuraPublisherSubject ($publisher.Subject + ' extra') $publisher.Subject } 'Unexpected certificate subject'
    Assert-Rejected { Assert-AuraReturnedImage "$work/unsigned-apps/arm64/aura-translation.exe" $app } 'differs from the submitted image'
    $changed = [IO.File]::ReadAllBytes($app)
    $changed[1024] = $changed[1024] -bxor 1
    [IO.File]::WriteAllBytes("$work/changed.exe", $changed)
    Assert-Rejected { Read-AuraSignedImage "$work/changed.exe" } 'image digest mismatch'
    Copy-Item -LiteralPath "$work/unsigned-apps/x64/aura-translation.exe" -Destination "$work/no-time.exe"
    & (Get-AuraSignTool) sign /f $pfx /p fixture-only /fd SHA256 "$work/no-time.exe" | Out-Null
    if ($LASTEXITCODE) { throw 'Could not create untimestamped fixture.' }
    Assert-Rejected { Read-AuraSignedImage "$work/no-time.exe" } 'Expected one RFC 3161 timestamp'
    New-AuraInstallerBatch $work $version
    Invoke-FixtureBatch installers installers
    Assert-Rejected {
        Assert-AuraSetupPayload "$work/signed/installers/Aura-Translation_${version}_x64-setup.exe" `
            "$work/signed/apps/arm64/aura-translation.exe" "$work/mismatch" x64 $version
    } 'Embedded application differs'
    foreach ($arch in $AuraTargets.Keys) {
        $name = "Aura-Translation_${version}_${arch}-setup.exe"
        $app = "$work/signed/apps/$arch/aura-translation.exe"
        $dir = "$work/verified/$arch"
        Assert-AuraSetupPayload "$work/signed/installers/$name" $app $dir $arch $version
        Assert-FixtureSignature "$dir/aura-translation.exe"
    }

    $key = "$work/test.key"
    & node $cli signer generate --ci -w $key -p fixture-only | Out-Null
    if ($LASTEXITCODE) { throw 'Fixture key generation failed.' }
    $release = New-AuraUpdateAssets -Work $work -Version $version -Notes 'Offline rehearsal' -Output $work `
        -PublicKey (Get-Content -LiteralPath "$key.pub" -Raw).Trim() -Key (Get-Content -LiteralPath $key -Raw).Trim() -Password 'fixture-only'
    $feed = Get-Content -LiteralPath "$release/latest.json" -Raw | ConvertFrom-Json
    $sums = @(Get-Content -LiteralPath "$release/SHA256SUMS.txt")
    if ($sums.Count -ne 7 -or $feed.version -cne $version -or $feed.notes -cne 'Offline rehearsal') {
        throw 'Wrong feed or release layout.'
    }
    $files = @(Get-ChildItem -LiteralPath $release -File | Where-Object Name -cne 'SHA256SUMS.txt')
    if ($files.Count -ne 7) { throw 'Expected seven release files in addition to the checksums.' }
    foreach ($asset in $files) {
        $digest = (Get-FileHash -LiteralPath $asset.FullName).Hash.ToLowerInvariant()
        if ($sums -cnotcontains "$digest  $($asset.Name)") { throw "Incorrect SHA-256 for $($asset.Name)." }
    }
    foreach ($arch in $AuraTargets.Keys) {
        $stem = "Aura-Translation_${version}_$arch"
        $file = "$release/$stem-setup.exe"
        $entry = $feed.platforms.($AuraTargets[$arch].platform)
        if ($entry.url -cne "https://github.com/MapleAllen/Aura-Translation/releases/download/v$version/$stem-setup.exe" -or
            $entry.signature -cne (Get-Content -LiteralPath "$file.sig" -Raw).Trim() -or
            (Get-FileHash -LiteralPath "$release/$stem-scoop.exe").Hash -cne (Get-FileHash -LiteralPath "$work/verified/$arch/aura-translation.exe").Hash) {
            throw "Invalid $arch feed or Scoop binary."
        }
        Assert-FixtureSignature $file
        Assert-FixtureSignature "$release/$stem-scoop.exe"
        & $verifier $file "$file.sig" "$key.pub" $version
        if ($LASTEXITCODE) { throw 'Failed to reverify finalized installer.' }
        & $verifier $file "$file.sig" "$key.pub" '0.0.0-invalid' 2>$null
        if (!$LASTEXITCODE) { throw 'Different version accepted.' }
        $changed = [IO.File]::ReadAllBytes($file)
        $changed[1024] = $changed[1024] -bxor 1
        [IO.File]::WriteAllBytes("$work/changed-setup.exe", $changed)
        Assert-Rejected { Read-AuraSignedImage "$work/changed-setup.exe" } 'image digest mismatch'
        & $verifier "$work/changed-setup.exe" "$file.sig" "$key.pub" $version 2>$null
        if (!$LASTEXITCODE) { throw 'Modified installer accepted.' }
        Write-Host "PASS $arch embedded, standalone and signed installer verification. Wrong version and modified bytes rejected."
    }
    Write-Host 'PASS two offline batches, 8 assets and 7 matching hashes. No production trust or release.'
} finally {
    $env:CARGO_NET_OFFLINE = $previousOffline
    if ($publisher) { $publisher.Dispose() }
    if ($tsa) { $tsa.Dispose() }
    $expected = [IO.Path]::GetFullPath("$root/artifacts/signpath fixture-$id")
    if ((Resolve-Path -LiteralPath $work).Path -cne $expected -or (Get-Item -LiteralPath $work).LinkType) {
        throw 'Unexpected fixture path.'
    }
    Remove-Item -LiteralPath $work -Recurse -Force
}
exit 0
