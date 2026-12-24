#Requires -Version 7.2
using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates

if (!('TestTimestampServer' -as [type])) {
    $references = @(Get-ChildItem -LiteralPath "$PSHOME/ref" -File -Filter '*.dll' | ForEach-Object FullName)
    $references += [Pkcs.SignedCms].Assembly.Location
    Add-Type -Path "$PSScriptRoot/TestTimestampServer.cs" -ReferencedAssemblies $references
}

function New-AuraFixtureCertificate([string]$Name, [string]$Purpose) {
    $rsa = [RSA]::Create(2048)
    try {
        $request = [CertificateRequest]::new("CN=Aura test $Name $([guid]::NewGuid())", $rsa,
            [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
        $usage = [OidCollection]::new()
        [void]$usage.Add([Oid]::new($Purpose))
        $request.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($usage, $true))
        $now = [datetimeoffset]::UtcNow
        return $request.CreateSelfSigned($now.AddMinutes(-2), $now.AddMinutes(30))
    } finally { $rsa.Dispose() }
}

function Add-AuraFixtureSignature([string]$File, [string]$Pfx, [X509Certificate2]$Tsa) {
    $server = [TestTimestampServer]::new($Tsa)
    try {
        & (Get-AuraSignTool) sign /f $Pfx /p fixture-only /fd SHA256 /tr $server.Url /td SHA256 $File | Out-Null
        if ($server.Completion.IsFaulted) { throw $server.Completion.Exception.GetBaseException() }
        if ($LASTEXITCODE -or !$server.Completion.Wait(10000)) { throw 'Disposable signing or timestamping failed.' }
    } finally { $server.Dispose() }
}
