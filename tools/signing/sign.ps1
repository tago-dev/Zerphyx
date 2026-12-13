<#
.SYNOPSIS
    Signs Zerphyx executables with a key from the current user's store.

.DESCRIPTION
    Adds an Authenticode signature (SHA-256) to each file, using the
    certificate with the given thumbprint in Cert:\CurrentUser\My, as
    new-signing-key.ps1 created it or as a CA-issued certificate is
    installed.

    For a self-signed key Windows reports the signature's status as
    "UnknownError" (the chain ends in a root it does not trust). That is
    expected: zerphyxd trusts the key by its pin, not through a root. The
    script fails only if the file was not signed by this certificate.

    See docs/SIGNING.md.

.EXAMPLE
    .\tools\signing\sign.ps1 -Thumbprint 0123ABCD... target\release\zerphyx-cli.exe
#>
# No positional binding: otherwise a second file name would be bound to
# -TimestampServer, the next parameter in order.
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory = $true)]
    [string] $Thumbprint,

    [Parameter(Mandatory = $true, ValueFromRemainingArguments = $true)]
    [string[]] $Path,

    # An RFC 3161 timestamp server. With a timestamp, a signature stays
    # valid after the certificate expires. Needs network access.
    [string] $TimestampServer
)

$ErrorActionPreference = 'Stop'

$certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$Thumbprint"
if (-not $certificate.HasPrivateKey) {
    throw "certificate $Thumbprint has no private key on this machine"
}

foreach ($file in $Path) {
    $arguments = @{
        FilePath      = $file
        Certificate   = $certificate
        HashAlgorithm = 'SHA256'
    }
    if ($TimestampServer) {
        $arguments.TimestampServer = $TimestampServer
    }
    $result = Set-AuthenticodeSignature @arguments
    if (-not $result.SignerCertificate -or
        $result.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) {
        throw "$file was not signed: $($result.StatusMessage)"
    }
    Write-Output "signed $file ($($result.Status))"
}
