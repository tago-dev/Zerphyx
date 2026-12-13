# Signing Zerphyx builds

`zerphyxd` serves only clients whose executable carries an intact
Authenticode signature by a key it trusts (ARCHITECTURE.md, "Security",
level 2). This page is how to make such a key, sign with it, and add a
CA-issued certificate later.

## How trust works

The service trusts **keys, not certificate authorities**. Each trusted key
is pinned by the SHA-256 of its public key, in
`crates/zerphyx-peer/trusted-signers.txt`, which is compiled into
`zerphyxd`. When a client connects, the service:

1. asks the kernel for the client's PID and the image it was started from;
2. runs `WinVerifyTrust` on that file (no revocation check, no network);
3. accepts the client only if the signature is intact **and** its signer's
   key is pinned.

A self-signed key makes Windows report "the chain ends in an untrusted
root". The service accepts that one error, and only for a pinned key.
Nothing is installed in any certificate store on users' machines, so a
pinned key gives no program trust anywhere else. A signature from a CA is
pinned the same way: being signed by *someone* is not enough.

A refused client gets `NotAuthorized` and is disconnected before `Hello`.

The service and its clients ship together in one installer, so the pinned
key only has to match within a release. Losing the key is not a disaster:
generate a new one, pin it, and the next release uses it.

## One-time setup: create the key

On the Windows machine that builds releases, in PowerShell:

```powershell
.\tools\signing\new-signing-key.ps1
```

Run it from Windows PowerShell or PowerShell 7 directly. If
`New-SelfSignedCertificate` says the `Cert` drive does not exist, a
Windows PowerShell started from PowerShell 7 inherited 7's module path:
open Windows PowerShell on its own instead.

It prints two lines:

```
thumbprint=3F2A...     # for sign.ps1
pin=9b1c...            # for trusted-signers.txt
```

The private key is created **non-exportable** in `Cert:\CurrentUser\My`:
it never leaves the machine and there is no `.pfx` file to leak. Add the
pin to `crates/zerphyx-peer/trusted-signers.txt` with a comment naming the
key, and commit it.

## Signing a build

```powershell
cargo build --release
.\tools\signing\sign.ps1 -Thumbprint 3F2A... `
    target\release\zerphyx-cli.exe target\release\zerphyxd.exe
```

The status shown for a self-signed key is `UnknownError`. That is expected
(Windows does not trust its root); the script fails only if the file was
not signed. Add `-TimestampServer http://time.certum.pl` (or another RFC
3161 server) to keep signatures valid after the certificate expires.

Sign every executable that talks to the pipe (the CLI, later the UI), and
`zerphyxd.exe` too, so clients can check the service the same way.

## Development and tests

`cargo build` output is not signed. To run against it:

```powershell
zerphyxd --console --allow-unsigned-clients
```

The flag turns the check off and the service logs a warning. On an
installed service it would have to be in the service's command line, which
only an administrator can change. The end-to-end tests pass it because the
test binaries are unsigned; `zerphyx-peer`'s `signing` test (CI) signs real
copies with a throwaway key through the scripts above.

`--trust-signer PIN` (repeatable) trusts an extra key without rebuilding.

With no pinned key and neither flag, `zerphyxd` refuses to start and says
why.

## Adding a CA-issued certificate (before public release)

A certificate from a public CA (e.g. Certum Standard Code Signing) is what
makes Windows and SmartScreen name the publisher instead of "Unknown
publisher". The service does not need it, but users do.

1. Once the certificate is issued and installed, get its pin. In
   PowerShell, with the certificate's thumbprint:

   ```powershell
   $c = Get-Item Cert:\CurrentUser\My\<thumbprint>
   $s = [Security.Cryptography.SHA256]::Create()
   ($s.ComputeHash($c.GetPublicKey()) | % { $_.ToString('x2') }) -join ''
   ```

   For a cloud key (Certum SimplySign), the certificate appears in the
   store while SimplySign Desktop is connected.
2. Add the pin to `trusted-signers.txt` next to the self-signed one.
3. Sign releases with it (`sign.ps1 -Thumbprint <thumbprint>`, with a
   timestamp server).
4. Once no supported release is signed with the self-signed key, remove
   its pin.

A renewed certificate on a **new** key needs a new pin; one re-issued on
the same key does not.

## What this does not stop

A process running as the same user can start a signed client and inject
code into it. Level 3 (an interactive session for every change) and the
policy's safety rules bound what such a caller can do.
