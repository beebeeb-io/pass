# package.ps1 — builds the app + the native-messaging host, signs them, embeds them in the per-user installer, signs that.
#   package.ps1 [-Release] [-SignCommand <script>] [-OutDir <dir>]
# -SignCommand: a script/command that takes one file path and signs it in place (Authenticode). Omitted = unsigned.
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
$flags = if ($Release) { @('--release') } else { @() }
if (-not $OutDir) { $OutDir = Join-Path $repo 'target\package' }

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
  & $cmd
  if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" }
}
function Sign-File([string]$file) {
  if (-not $SignCommand) { return }
  & $SignCommand $file
  if ($LASTEXITCODE -ne 0) { throw "signing $file failed ($LASTEXITCODE)" }
}

# Release host skips nothing: a signed build must pass the Authenticode check; unsigned local packaging needs dev-unsigned.
$nmFeatures = if ($Release -and -not $SignCommand) { @('--features', 'dev-unsigned') } else { @() }

Invoke-Checked 'build app' { cargo build -p beebeeb-pass-desktop @flags }
Invoke-Checked 'build host' { cargo build -p beebeeb-pass-nm @flags @nmFeatures }

$payload = Join-Path $OutDir 'payload'
if (Test-Path $payload) { Remove-Item -Recurse -Force $payload }
New-Item -ItemType Directory -Force $payload | Out-Null
foreach ($exe in 'beebeeb-pass.exe', 'beebeeb-pass-nm.exe') {
  Copy-Item (Join-Path $repo "target\$profileDir\$exe") $payload
  Sign-File (Join-Path $payload $exe)
}

$env:BB_PASS_PAYLOAD_DIR = $payload
try {
  Invoke-Checked 'build setup' { cargo build -p beebeeb-pass-setup @flags }
} finally {
  Remove-Item Env:\BB_PASS_PAYLOAD_DIR -ErrorAction SilentlyContinue
}
$setup = Join-Path $OutDir 'beebeeb-pass-setup.exe'
Copy-Item (Join-Path $repo "target\$profileDir\beebeeb-pass-setup.exe") $setup -Force
Sign-File $setup
Write-Output "packaged: $setup"
