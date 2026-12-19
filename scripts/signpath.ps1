#Requires -Version 7.2
# The two GitHub artifacts each contain exactly two PEs. No callbacks or
# credentials are involved in preparing an artifact or compiling NSIS.
. "$PSScriptRoot/windows-signing.ps1"
. "$PSScriptRoot/authenticode.ps1"

$AuraTargets = [ordered]@{
    x64 = @{ triple = 'x86_64-pc-windows-msvc'; platform = 'windows-x86_64' }
    arm64 = @{ triple = 'aarch64-pc-windows-msvc'; platform = 'windows-aarch64' }
}

function Get-AuraWindowsVersion([string]$Tag) {
    $options = if ($Tag) { '--tag', $Tag }
    $version = & node "$PSScriptRoot/version.mjs" @options
    if ($LASTEXITCODE) { throw 'Version validation failed.' }
    $config = Get-Content -LiteralPath "$PSScriptRoot/../src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json
    if ($config.identifier -cne 'com.aura.translation' -or $config.plugins.updater.requireSignedVersion -isnot [bool] -or
        !$config.plugins.updater.requireSignedVersion -or $config.bundle.windows.signCommand -or
        $config.bundle.windows.certificateThumbprint -or $env:VITE_AURA_GUEST_TRIAL -eq '1') {
        throw 'Unexpected identity, updater policy, local signer or guest build.'
    }
    return $version
}

function Assert-AuraFiles([string]$Directory, [string[]]$Files) {
    $base = Get-Item -LiteralPath $Directory
    if (!$base.PSIsContainer -or $base.LinkType) { throw "Expected a real directory at $Directory." }
    $paths = @(Get-ChildItem -LiteralPath $base.FullName -Force -Recurse | ForEach-Object {
        if ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected link in signing artifact.' }
        if (!$_.PSIsContainer) { [IO.Path]::GetRelativePath($base.FullName, $_.FullName).Replace('\','/') }
    })
    if ($paths.Count -ne $Files.Count -or (Compare-Object -ReferenceObject $Files -DifferenceObject $paths -CaseSensitive)) {
        throw "Unexpected artifact contents in $Directory."
    }
}

function Assert-AuraUnsigned([string]$File) {
    if ((Get-AuthenticodeSignature -LiteralPath $File).Status -ne 'NotSigned') {
        throw "Expected unsigned input at $File."
    }
    $stream = [IO.File]::OpenRead((Resolve-Path -LiteralPath $File).Path)
    try {
        $pe = [Reflection.PortableExecutable.PEReader]::new($stream)
        $table = $pe.PEHeaders.PEHeader.CertificateTableDirectory
        if ($table.Size -or $table.RelativeVirtualAddress) { throw 'Unexpected PE certificate table before signing.' }
    } finally {
        if ($pe) { $pe.Dispose() }
        $stream.Dispose()
    }
}

function Assert-AuraReturnedImage([string]$Original, [string]$Signed) {
    Assert-AuraUnsigned $Original
    if ((Get-AuraImageHash $Original) -cne (Get-AuraImageHash $Signed)) {
        throw "The returned signed PE differs from the submitted image for $Signed."
    }
}

function Assert-AuraNssApplication([string]$File, [string]$Arch, [string]$Version) {
    & "$PSScriptRoot/assert-windows-binary.ps1" $File $Arch $Version -RequireNoGuestTrial
    $values = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($File))
    if (!$values.Contains('__TAURI_BUNDLE_TYPE_VAR_NSS') -or $values.Contains('__TAURI_BUNDLE_TYPE_VAR_UNK')) {
        throw "Missing or ambiguous NSIS marker in $File."
    }
}

function Assert-AuraSetupPayload {
    param([string]$Setup, [string]$App, [string]$Directory, [string]$Arch, [string]$Version)
    $info = (Get-Item -LiteralPath $Setup).VersionInfo
    if ($info.ProductName -cne 'Aura Translation' -or $info.ProductVersion -cne $Version -or $info.FileVersion -cne $Version) {
        throw "Unexpected NSIS product or version in $Setup."
    }
    $extracted = Expand-AuraInstaller -Installer $Setup -Directory $Directory
    $inner = Join-Path $extracted 'aura-translation.exe'
    Assert-AuraNssApplication $inner $Arch $Version
    if ($App -and (Get-FileHash -LiteralPath $inner).Hash -cne (Get-FileHash -LiteralPath $App).Hash) {
        throw "Embedded application differs from the standalone $Arch application."
    }

    # These third-party Tauri/NSIS plugins are outside the Foundation signing
    # scope. Re-review the pinned bytes when upgrading the installer toolchain.
    $plugins = @{
        'nsDialogs.dll' = '9C76F4D53CEEE2A471C936E0899688405E1009CE962D140E9ACB49ED68D114CB'
        'nsis_tauri_utils.dll' = '5BA143B5DB4A87D32D6E7802E033330AAE56CBCEABE0D1E3BA41948385AD4709'
        'NSISdl.dll' = 'D3E61C4DF837625AC0503CEA5B6765A04D37FC35399899A5503B53A3108BFBF6'
        'StartMenu.dll' = '39870682E7D1C026CD2B33CA25591DB28250DDE17DE7EB1FEEC404222D534FFC'
        'System.dll' = 'AFE032F942E2ED0BF7494EC08BA813F5739FB522C640BDE81D30ECAF9F894432'
    }
    $folder = Join-Path $extracted '$PLUGINSDIR'
    foreach ($name in $plugins.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $folder $name)).Hash -cne $plugins[$name]) {
            throw "Unreviewed NSIS plug-in $name."
        }
    }
    $uninstaller = @(Get-ChildItem -LiteralPath $extracted -File -Filter 'uninstall.exe*')
    if ($uninstaller.Count -ne 1 -or $uninstaller[0].Name -cnotin @('uninstall.exe', 'uninstall.exe.nsis') -or
        !$uninstaller[0].Length) { throw 'Expected the NSIS-generated uninstaller or its delta.' }
    $members = @('aura-translation.exe', $uninstaller[0].Name, '$PLUGINSDIR/modern-wizard.bmp')
    $members += @($plugins.Keys | ForEach-Object { '$PLUGINSDIR/' + $_ })
    Assert-AuraFiles $extracted $members
    if ($uninstaller[0].Name -ceq 'uninstall.exe' -and ($uninstaller[0].VersionInfo.ProductName -cne 'Aura Translation' -or
        $uninstaller[0].VersionInfo.ProductVersion -cne $Version)) { throw 'Unexpected NSIS uninstaller metadata.' }
    Write-Host "Verified $Arch embedded SHA-256 $((Get-FileHash -LiteralPath $inner).Hash) and all five NSIS plugins."
}

function New-AuraApplicationBatch([string]$Work, [string]$Version) {
    $root = Split-Path $PSScriptRoot
    foreach ($arch in $AuraTargets.Keys) {
        $release = "$root/src-tauri/target/$($AuraTargets[$arch].triple)/release"
        $raw = "$release/aura-translation.exe"
        $setup = "$release/bundle/nsis/Aura Translation_${Version}_${arch}-setup.exe"
        Assert-AuraUnsigned $raw
        Assert-AuraUnsigned $setup
        & "$PSScriptRoot/assert-windows-binary.ps1" $raw $arch $Version -RequireNoGuestTrial
        $digest = Get-AuraNsisPayloadHash $raw
        $smoke = "$Work/smoke/$arch"
        $embedded = "$smoke/aura-translation.exe"
        Assert-AuraSetupPayload $setup $null $smoke $arch $Version
        Assert-AuraUnsigned $embedded
        if ((Get-FileHash -LiteralPath $embedded).Hash -cne $digest) {
            throw 'Tauri changed more than the NSIS bundle marker.'
        }
        $dest = New-Item -ItemType Directory -Path "$Work/unsigned-apps/$arch"
        [IO.File]::Copy($embedded, (Join-Path $dest.FullName 'aura-translation.exe'))
    }
    Assert-AuraFiles "$Work/unsigned-apps" @('x64/aura-translation.exe', 'arm64/aura-translation.exe')
}

function Initialize-AuraNsisProjects([string]$Work, [string]$Version) {
    # Render on this runner from the raw build inputs, before the first request.
    # Never run a .nsi, signing plan or compiler taken from a workflow artifact.
    $root = Split-Path $PSScriptRoot
    foreach ($arch in $AuraTargets.Keys) {
        $target = $AuraTargets[$arch].triple
        $stage = "$Work/projects/$arch"
        Copy-AuraBundleProject -Stage $stage -Target $target
        Push-Location -LiteralPath $stage
        try {
            & node "$root/node_modules/@tauri-apps/cli/tauri.js" bundle --ci --no-sign --bundles nsis --target $target
            if ($LASTEXITCODE) { throw "Failed to render the unsigned $arch template." }
        } finally { Pop-Location }
        $release = "$stage/src-tauri/target/$target/release"
        $setup = "$release/bundle/nsis/Aura Translation_${Version}_${arch}-setup.exe"
        Assert-AuraUnsigned $setup
        Assert-AuraSetupPayload $setup "$Work/unsigned-apps/$arch/aura-translation.exe" "$Work/rendered/$arch" $arch $Version
    }
}

function New-AuraInstallerBatch([string]$Work, [string]$Version) {
    $output = (New-Item -ItemType Directory -Path "$Work/unsigned-installers").FullName
    $compiler = "$env:LOCALAPPDATA/tauri/NSIS/makensis.exe"
    foreach ($arch in $AuraTargets.Keys) {
        $app = (Resolve-Path -LiteralPath "$Work/signed/apps/$arch/aura-translation.exe").Path
        $hash = (Get-FileHash -LiteralPath $app).Hash
        $release = "$Work/projects/$arch/src-tauri/target/$($AuraTargets[$arch].triple)/release"
        $dir = "$release/nsis/$arch"
        $source = Read-AuraNsisTemplate "$dir/installer.nsi"
        $raw = (Resolve-Path -LiteralPath "$release/aura-translation.exe").Path
        $definition = '!define MAINBINARYSRCPATH "' + $raw + '"'
        if (!$source.Contains($definition) -or !$source.Contains('!define MAINBINARYNAME "aura-translation"') -or
            !$source.Contains('!define BUNDLEID "com.aura.translation"') -or !$source.Contains('!define OUTFILE "nsis-output.exe"') -or
            !$source.Contains('!define ARCH "' + $arch + '"') -or !$source.Contains('!define UNINSTALLERSIGNCOMMAND ""') -or
            !$source.Contains('File "${MAINBINARYSRCPATH}"') -or $app.Contains('$')) {
            throw "Unexpected Tauri template or unsafe application path for $arch."
        }
        $source.Replace($definition, '!define MAINBINARYSRCPATH "' + $app + '"') |
            Set-Content -LiteralPath "$dir/signed-input.nsi" -Encoding utf8BOM
        # makensis embeds the already signed application verbatim. Tauri never
        # receives this file as a bundling input, even if its defaults change.
        & $compiler /V2 /WX "$dir/signed-input.nsi"
        if ($LASTEXITCODE) { throw "makensis failed for $arch." }
        if ((Get-FileHash -LiteralPath $app).Hash -cne $hash) { throw 'The signed input changed during packaging.' }
        $setup = "$output/Aura-Translation_${Version}_${arch}-setup.exe"
        [IO.File]::Copy("$dir/nsis-output.exe", $setup)
        Assert-AuraUnsigned $setup
        Assert-AuraSetupPayload $setup $app "$Work/repacked/$arch" $arch $Version
    }
    Assert-AuraFiles $output @($AuraTargets.Keys | ForEach-Object { "Aura-Translation_${Version}_$_-setup.exe" })
}

# Only these release gates accept output from the remote signer. The offline
# regression checks its own ephemeral identities separately, outside these gates.
function Assert-AuraSignedApplications([string]$Work, [string]$Version) {
    $names = @('x64/aura-translation.exe', 'arm64/aura-translation.exe')
    Assert-AuraFiles "$Work/unsigned-apps" $names
    Assert-AuraFiles "$Work/signed/apps" $names
    foreach ($arch in $AuraTargets.Keys) {
        $file = "$Work/signed/apps/$arch/aura-translation.exe"
        Assert-AuraReturnedImage "$Work/unsigned-apps/$arch/aura-translation.exe" $file
        Assert-AuraNssApplication $file $arch $Version
        Assert-AuraTrustedPublisher $file
    }
}

function Assert-AuraSignedRelease([string]$Work, [string]$Version) {
    Assert-AuraSignedApplications $Work $Version
    Assert-AuraFiles "$Work/unsigned-installers" @($AuraTargets.Keys | ForEach-Object { "Aura-Translation_${Version}_$_-setup.exe" })
    $expected = foreach ($arch in $AuraTargets.Keys) {
        "apps/$arch/aura-translation.exe"
        "installers/Aura-Translation_${Version}_${arch}-setup.exe"
    }
    Assert-AuraFiles "$Work/signed" $expected
    foreach ($arch in $AuraTargets.Keys) {
        $name = "Aura-Translation_${Version}_${arch}-setup.exe"
        $file = "$Work/signed/installers/$name"
        $app = "$Work/signed/apps/$arch/aura-translation.exe"
        Assert-AuraReturnedImage "$Work/unsigned-installers/$name" $file
        Assert-AuraTrustedPublisher $file
        $dir = "$Work/verified/$arch"
        Assert-AuraSetupPayload $file $app $dir $arch $Version
        Assert-AuraTrustedPublisher "$dir/aura-translation.exe"
    }
}
