$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot

$checks = @(
  @{
    Name = "Duplicate root vendor tree"
    Path = Join-Path $repoRoot "vendor\trust-wallet-core"
    ShouldExist = $false
  },
  @{
    Name = "No remaining vaulted-core vendor tree"
    Path = Join-Path $repoRoot "vaulted-core\vendor\trust-wallet-core"
    ShouldExist = $false
  }
)

$failed = $false

foreach ($check in $checks) {
  $exists = Test-Path $check.Path
  if ($exists -ne $check.ShouldExist) {
    Write-Host "[FAIL] $($check.Name): $($check.Path)" -ForegroundColor Red
    $failed = $true
  } else {
    Write-Host "[OK]   $($check.Name)" -ForegroundColor Green
  }
}

$patterns = @(
  "TWHDWalletMnemonic\(",
  "TWHDWalletSeed\(",
  "binaryTarget\(",
  "maven\.pkg\.github\.com",
  "trust-wallet-core",
  "TrustWalletCore",
  "TWC_LIB_DIR"
)

$pathsToScan = @(
  (Join-Path $repoRoot "vaulted-core"),
  (Join-Path $repoRoot "src-tauri"),
  (Join-Path $repoRoot "frontend")
)

foreach ($pattern in $patterns) {
  $hits = Get-ChildItem -Path $pathsToScan -Recurse -File |
    Where-Object { $_.FullName -notmatch "\\target\\" -and $_.FullName -notmatch "\\dist\\" -and $_.FullName -notmatch "\\vendor\\" } |
    Select-String -Pattern $pattern

  if ($hits) {
    Write-Host "[FAIL] Forbidden pattern found: $pattern" -ForegroundColor Red
    $hits | ForEach-Object {
      Write-Host "       $($_.Path):$($_.LineNumber)"
    }
    $failed = $true
  } else {
    Write-Host "[OK]   Forbidden pattern absent: $pattern" -ForegroundColor Green
  }
}

if ($failed) {
  exit 1
}

Write-Host "Third-party policy checks passed." -ForegroundColor Green
