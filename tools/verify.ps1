#Requires -Version 7.0
# Run offline fixtures first. No toolbox, account or running board is needed.
[CmdletBinding()]
param([string]$ResourceRoot, [switch]$Offline)
$ErrorActionPreference = 'Stop'
$previousRoot = $env:ROCO_TEST_ROOT
$previousOffline = $env:CARGO_NET_OFFLINE
if ($ResourceRoot) {
    $ResourceRoot = (Resolve-Path -LiteralPath $ResourceRoot).Path
    if (Test-Path -LiteralPath (Join-Path $ResourceRoot '维护/运行环境/3-战斗看板') -PathType Container) {
        $ResourceRoot = Join-Path $ResourceRoot '维护/运行环境'
    }
}
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    $env:ROCO_TEST_ROOT = $ResourceRoot
    & "$PSScriptRoot/test-toolbox.ps1"
    cargo fmt --all --check
    if ($LASTEXITCODE) { throw 'Rust 格式检查失败。' }
    cargo clippy --workspace --locked --all-targets -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy 检查失败。' }
    $testArgs = @('test','--workspace','--locked')
    if ($ResourceRoot) { $testArgs += @('--','--include-ignored') }
    cargo @testArgs
    if ($LASTEXITCODE) { throw 'Rust 测试失败。' }
} finally {
    $env:ROCO_TEST_ROOT = $previousRoot
    $env:CARGO_NET_OFFLINE = $previousOffline
    Pop-Location
}
