<#
.SYNOPSIS
  Fail-closed Authenticode release gate for the Pass Windows release (modelled on Drive's gate).

.DESCRIPTION
  Verifies, with counts and per-file evidence, that every Windows artifact we
  publish is Authenticode-signed, by the expected publisher, and timestamped:

    - Status is Valid
    - signer subject contains CN=Initlabs B.V.
    - an RFC3161 timestamp counter-signature is present

  Modes:
    -Files <paths>      verify each listed file
    -Setups <paths>     run each beebeeb-pass-setup.exe with `--extract <dir>`
                        and verify the app and the native-messaging host inside
                        it; both must be present, anything else is a FAILURE
    -SelfTest           red-proof: assert this guard REJECTS an unsigned file
                        and a wrong-signer file. Exits non-zero if the guard
                        accepts either.

  Exit code 0 only if every required check passed. This runs in release CI
  before artifacts are uploaded, so an unsigned or wrongly-signed build can
  never reach the GitHub release (task 1617: "invalid/missing signature blocks
  candidate publication").
#>
[CmdletBinding()]
param(
  [string[]]$Files = @(),
  [string[]]$Setups = @(),
  [string]$ExpectSigner = 'CN=Initlabs B.V.',
  [switch]$SelfTest
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:Checked = 0
$script:Failed = 0

function Test-Signature([string]$Path, [string]$Expect) {
  <# Returns $true when the file passes; prints one evidence line. #>
  $script:Checked++
  if (-not (Test-Path -LiteralPath $Path)) {
    Write-Host "FAIL  $Path - file not found"
    $script:Failed++
    return $false
  }
  $sig = Get-AuthenticodeSignature -LiteralPath $Path
  $hash = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
  $signer = if ($sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { '<none>' }
  $stamp = if ($sig.TimeStamperCertificate) { $sig.TimeStamperCertificate.Subject } else { '<none>' }
  $ok = ($sig.Status -eq 'Valid') -and ($signer -match [regex]::Escape($Expect)) -and ($sig.TimeStamperCertificate -ne $null)
  if ($ok) {
    Write-Host ("PASS  {0}  status={1}  signer=[{2}]  tsa=[{3}]  sha256={4}" -f $Path, $sig.Status, $signer, $stamp, $hash)
  } else {
    Write-Host ("FAIL  {0}  status={1}  signer=[{2}]  tsa=[{3}]  sha256={4}" -f $Path, $sig.Status, $signer, $stamp, $hash)
    $script:Failed++
  }
  return $ok
}

function Invoke-SetupExtraction([string]$Setup) {
  # The setup embeds the app and the host; `--extract <dir>` writes them out
  # without installing anything. Run it with Start-Process so the exit code is
  # reliable for a GUI-subsystem exe.
  $work = Join-Path $env:TEMP ("beebeeb-pass-guard-" + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Force -Path $work | Out-Null
  try {
    if (-not (Test-Path -LiteralPath $Setup)) {
      Write-Host "FAIL  $Setup - file not found"
      $script:Failed++
      return
    }
    $p = Start-Process -FilePath $Setup -ArgumentList @('--quiet', '--extract', "`"$work`"") -PassThru
    # Hard timeout: a hung setup (e.g. a modal dialog) must fail the gate fast, not eat the job.
    if (-not $p.WaitForExit(120000)) {
      try { $p.Kill() } catch { }
      Write-Host "FAIL  $Setup - --extract did not exit within 120 s (killed)"
      $script:Failed++
      return
    }
    if ($p.ExitCode -ne 0) {
      Write-Host "FAIL  $Setup - --extract failed (exit $($p.ExitCode))"
      $script:Failed++
      return
    }
    foreach ($name in 'beebeeb-pass.exe', 'beebeeb-pass-nm.exe') {
      $f = Join-Path $work $name
      if (-not (Test-Path -LiteralPath $f)) {
        Write-Host "FAIL  $Setup - payload has no $name (guard cannot prove it is signed)"
        $script:Failed++
        continue
      }
      [void](Test-Signature -Path $f -Expect $ExpectSigner)
    }
    $extra = @(Get-ChildItem -Path $work -File -Include '*.exe', '*.dll' | Where-Object { $_.Name -notin 'beebeeb-pass.exe', 'beebeeb-pass-nm.exe' })
    foreach ($f in $extra) { [void](Test-Signature -Path $f.FullName -Expect $ExpectSigner) }
    Write-Host ("INFO  {0} - extracted payload checked ({1} extra PE file(s))" -f $Setup, $extra.Count)
  } finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
  }
}

function Invoke-SelfTest {
  # Red-proof: the guard must REJECT (a) an unsigned file and (b) a file signed
  # by the wrong publisher. SelfTest passes only if both are rejected.
  Write-Host '=== self-test: guard must reject bad artifacts (red-proof) ==='
  $badDir = Join-Path $env:TEMP ('beebeeb-guard-selftest-' + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Force -Path $badDir | Out-Null
  $okAll = $true
  try {
    # (a) unsigned fixture: a real PE-like blob with no signature at all.
    $unsigned = Join-Path $badDir 'unsigned-fixture.exe'
    $bytes = New-Object byte[] 4096
    (New-Object System.Random).NextBytes($bytes)
    [System.IO.File]::WriteAllBytes($unsigned, $bytes)

    $accepted = Test-Signature -Path $unsigned -Expect $ExpectSigner
    if ($accepted) {
      Write-Host 'SELFTEST-FAIL  unsigned fixture was ACCEPTED - guard is broken'
      $okAll = $false
    } else {
      Write-Host 'SELFTEST-PASS  unsigned fixture correctly rejected'
    }

    # (b) wrong-signer fixture: a genuinely signed system binary (Microsoft),
    # which must be rejected because the publisher is not Initlabs B.V.
    $foreign = Join-Path $env:SystemRoot 'System32\cmd.exe'
    $accepted = Test-Signature -Path $foreign -Expect $ExpectSigner
    if ($accepted) {
      Write-Host 'SELFTEST-FAIL  wrong-signer fixture was ACCEPTED - guard is broken'
      $okAll = $false
    } else {
      Write-Host 'SELFTEST-PASS  wrong-signer fixture (cmd.exe, Microsoft-signed) correctly rejected'
    }
  } finally {
    Remove-Item -Recurse -Force $badDir -ErrorAction SilentlyContinue
  }
  if (-not $okAll) {
    Write-Host 'SELFTEST-RESULT FAIL (guard accepted a bad artifact)'
    exit 1
  }
  Write-Host 'SELFTEST-RESULT PASS (guard rejected unsigned + wrong-signer fixtures)'
  exit 0
}

if ($SelfTest) { Invoke-SelfTest }

if ($Files.Count -eq 0 -and $Setups.Count -eq 0) {
  Write-Host 'Usage: verify-authenticode.ps1 -Files <paths> [-Setups <setups>] | -SelfTest'
  exit 2
}

foreach ($f in $Files) {
  [void](Test-Signature -Path $f -Expect $ExpectSigner)
}
foreach ($i in $Setups) {
  Invoke-SetupExtraction -Setup $i
}

Write-Host ("SUMMARY  checked={0}  failed={1}  expected_signer=[{2}]" -f $script:Checked, $script:Failed, $ExpectSigner)
if ($script:Checked -eq 0) {
  Write-Host 'SUMMARY-RESULT FAIL (no files were checked - gate must never pass empty)'
  exit 1
}
if ($script:Failed -gt 0) {
  Write-Host 'SUMMARY-RESULT FAIL (unsigned or wrongly-signed artifact present)'
  exit 1
}
Write-Host 'SUMMARY-RESULT PASS (all artifacts Valid, expected signer, timestamped)'
exit 0
