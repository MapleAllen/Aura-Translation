#Requires -Version 7.2
using namespace System.Security.Cryptography.Pkcs
using namespace System.Formats.Asn1

if (!('AuthenticodeHash' -as [type])) {
    Add-Type -Path "$PSScriptRoot/AuthenticodeHash.cs"
}

function Get-AuraImageHash([string]$File) {
    [Convert]::ToHexString([AuthenticodeHash]::Compute((Resolve-Path -LiteralPath $File).Path))
}

function Read-AuraSignedImage([string]$File) {
    # Expect exactly one embedded WIN_CERTIFICATE (PKCS#7) at EOF.
    $stream = [IO.File]::OpenRead((Resolve-Path -LiteralPath $File).Path)
    try {
        $pe = [Reflection.PortableExecutable.PEReader]::new($stream)
        $table = $pe.PEHeaders.PEHeader.CertificateTableDirectory
        if ($table.Size -le 8 -or $table.RelativeVirtualAddress -le 0 -or
            $table.RelativeVirtualAddress + $table.Size -ne $stream.Length) {
            throw "Missing or malformed PE certificate table in $File."
        }
        $stream.Position = $table.RelativeVirtualAddress
        $reader = [IO.BinaryReader]::new($stream)
        $size = $reader.ReadUInt32()
        if ($size -le 8 -or ($size + 7 -band -8) -ne $table.Size -or
            $reader.ReadUInt16() -ne 0x200 -or $reader.ReadUInt16() -ne 2) {
            throw "Expected a single Authenticode certificate in $File."
        }
        $cms = [SignedCms]::new()
        $cms.Decode($reader.ReadBytes($size - 8))
    } finally {
        if ($pe) { $pe.Dispose() }
        $stream.Dispose()
    }

    if ($cms.ContentInfo.ContentType.Value -ne '1.3.6.1.4.1.311.2.1.4' -or $cms.SignerInfos.Count -ne 1) {
        throw "Expected one Authenticode signer in $File."
    }
    # Check the CMS signature AND the digest in SpcIndirectDataContent.
    # Chain policy is applied separately by Windows for every release file.
    $cms.CheckSignature($true)
    $data = [AsnReader]::new($cms.ContentInfo.Content, [AsnEncodingRules]::BER).ReadSequence()
    [void]$data.ReadEncodedValue()
    $digest = $data.ReadSequence()
    $algorithm = $digest.ReadSequence().ReadObjectIdentifier()
    if ($algorithm -ne '2.16.840.1.101.3.4.2.1' -or
        [Convert]::ToHexString($digest.ReadOctetString()) -cne (Get-AuraImageHash $File)) {
        throw "Authenticode image digest mismatch for $File."
    }
    $signer = $cms.SignerInfos[0]
    if ($signer.UnsignedAttributes.Oid.Value -contains '1.3.6.1.4.1.311.2.4.1') {
        throw "Unexpected nested Authenticode signature in $File."
    }
    $stamps = @($signer.UnsignedAttributes | Where-Object {
        $_.Oid.Value -in @('1.3.6.1.4.1.311.3.3.1', '1.2.840.113549.1.9.16.2.14')
    })
    if ($stamps.Count -ne 1 -or $stamps[0].Values.Count -ne 1) { throw "Expected one RFC 3161 timestamp in $File." }
    $raw = $stamps[0].Values[0].RawData
    $token = $tsa = $null
    $consumed = 0
    if (![Rfc3161TimestampToken]::TryDecode($raw, [ref]$token, [ref]$consumed) -or
        $consumed -ne $raw.Length -or !$token.VerifySignatureForSignerInfo($signer, [ref]$tsa, $cms.Certificates)) {
        throw "Invalid RFC 3161 timestamp in $File."
    }
    [pscustomobject]@{ Publisher = $signer.Certificate; TimestampAuthority = $tsa; Timestamp = $token.TokenInfo.Timestamp }
}

function Assert-AuraPublisherSubject([string]$Actual, [string]$Expected) {
    if ([string]::IsNullOrWhiteSpace($Expected) -or
        ![string]::Equals($Actual, $Expected, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Unexpected certificate subject. Check the full SIGNPATH_EXPECTED_SUBJECT against the approved certificate.'
    }
}

function Assert-AuraTrustedPublisher([string]$File) {
    $signTool = Get-AuraSignTool
    & $signTool verify /pa /all /tw $File | Out-Null
    if ($LASTEXITCODE) { throw "SignTool publisher or timestamp validation failed for $File." }
    $signature = Get-AuthenticodeSignature -LiteralPath $File
    if ($signature.Status -ne 'Valid' -or $signature.SignatureType -ne 'Authenticode' -or
        !$signature.TimeStamperCertificate -or !$signature.SignerCertificate) {
        throw "Windows did not validate the embedded signer and timestamp for $File."
    }
    Assert-AuraPublisherSubject $signature.SignerCertificate.Subject $env:SIGNPATH_EXPECTED_SUBJECT
    $evidence = Read-AuraSignedImage $File
    # Compare two readings of this file. Neither thumbprint is a release pin.
    if ($signature.SignerCertificate.Thumbprint -ne $evidence.Publisher.Thumbprint -or
        $signature.TimeStamperCertificate.Thumbprint -ne $evidence.TimestampAuthority.Thumbprint) {
        throw "Windows and the embedded signature disagree for $File."
    }
    Write-Host "Verified trusted publisher and RFC 3161 timestamp for $File."
}
