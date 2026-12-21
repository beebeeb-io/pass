# package.ps1 — builds the app + the native-messaging host, signs them, embeds them in the per-user installer, signs that.
#   package.ps1 [-Release] [-SignCommand <script>] [-OutDir <dir>]
# -SignCommand: a script/command that takes one file path and signs it in place (Authenticode). Omitted = unsigned.
# -Release requires -SignCommand: a release build never uses the host's dev-unsigned feature.
# Output: <OutDir>\beebeeb-pass-setup.exe (default <repo>\target\package).
param(
  [switch]$Release,
  [string]$SignCommand = '',
  [string]$OutDir = ''
)
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '..\..')
Set-Location $repo
$profileDir = if ($Release) { 'release' } else { 'debug' }
$flags = @(if ($Release) { '--release' })
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
if (-not $OutDir) { $OutDir = Join-Path $targetDir 'package' }

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
  & $cmd
  if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" }
}
function Sign-File([string]$file) {
  if (-not $SignCommand) { return }
  & $SignCommand $file
  if ($LASTEXITCODE -ne 0) { throw "signing $file failed ($LASTEXITCODE)" }
}

if ($Release -and -not $SignCommand) { throw '-Release needs -SignCommand: release builds are always signed (no dev-unsigned)' }

Invoke-Checked 'build app' { cargo build -p beebeeb-pass-desktop @flags }
Invoke-Checked 'build host' { cargo build -p beebeeb-pass-nm @flags }

$payload = Join-Path $OutDir 'payload'
if (Test-Path $payload) { Remove-Item -Recurse -Force $payload }
New-Item -ItemType Directory -Force $payload | Out-Null
foreach ($exe in 'beebeeb-pass.exe', 'beebeeb-pass-nm.exe') {
  Copy-Item (Join-Path $targetDir "$profileDir\$exe") $payload
  Sign-File (Join-Path $payload $exe)
}

$env:BB_PASS_PAYLOAD_DIR = $payload
try {
  Invoke-Checked 'build setup' { cargo build -p beebeeb-pass-setup @flags }
} finally {
  Remove-Item Env:\BB_PASS_PAYLOAD_DIR -ErrorAction SilentlyContinue
}
$setup = Join-Path $OutDir 'beebeeb-pass-setup.exe'
Copy-Item (Join-Path $targetDir "$profileDir\beebeeb-pass-setup.exe") $setup -Force
Sign-File $setup
Write-Output "packaged: $setup"
