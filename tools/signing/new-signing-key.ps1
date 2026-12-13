<#
.SYNOPSIS
    Creates the key that signs Zerphyx builds, and prints its pin.

.DESCRIPTION
    Generates a self-signed code-signing certificate in the current user's
    certificate store (Cert:\CurrentUser\My). The private key is created
    non-exportable: it never leaves this machine, and no .pfx file exists to
    leak. Nothing is added to any trusted root store.

    Prints two lines:
        thumbprint=<the certificate's thumbprint, for sign.ps1>
        pin=<the SHA-256 key pin, for crates/zerphyx-peer/trusted-signers.txt>

    See docs/SIGNING.md.

.EXAMPLE
    .\tools\signing\new-signing-key.ps1
#>
[CmdletBinding()]
param(
    # The certificate's subject; Windows shows its CN as the publisher.
    [string] $Subject = 'CN=Zerphyx',
    # How long the certificate is valid. A signature without a timestamp
    # stops verifying when it expires, so keep this long.
    [int] $ValidDays = 3650
)

$ErrorActionPreference = 'Stop'

$certificate = New-SelfSignedCertificate `
    -Type CodeSigningCert `
    -Subject $Subject `
    -CertStoreLocation 'Cert:\CurrentUser\My' `
    -KeyAlgorithm RSA `
    -KeyLength 3072 `
    -HashAlgorithm SHA256 `
    -KeyExportPolicy NonExportable `
    -NotAfter (Get-Date).AddDays($ValidDays)

# The pin is the SHA-256 of the public key bytes (the subjectPublicKey BIT
# STRING), which is what zerphyxd hashes on its side.
$sha256 = [System.Security.Cryptography.SHA256]::Create()
try {
    $digest = $sha256.ComputeHash($certificate.GetPublicKey())
} finally {
    $sha256.Dispose()
}
$pin = ($digest | ForEach-Object { $_.ToString('x2') }) -join ''

Write-Output "thumbprint=$($certificate.Thumbprint)"
Write-Output "pin=$pin"
