#Requires -Version 7.0
# Keep remapped artifacts out of the live dashboard's build directory.
[CmdletBinding()]
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
$savedFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    $meta = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE) { throw '读取工作区失败' }
    $target = Join-Path $meta.target_directory 'package'
    $workspace = Split-Path -Parent $root
    $prefixes = [ordered]@{}
    if ($HOME) { $prefixes[$HOME] = '/home' }
    if ((Test-Path -LiteralPath (Join-Path $workspace '3-战斗看板')) -or (Test-Path -LiteralPath (Join-Path $workspace '维护/运行环境/3-战斗看板'))) {
        $prefixes[$workspace] = '/workspace'
    }
    $prefixes[$root] = '/src'
    if ($env:CARGO_HOME) { $prefixes[$env:CARGO_HOME] = '/cargo' }
    if ($env:RUSTUP_HOME) { $prefixes[$env:RUSTUP_HOME] = '/rustup' }
    $prefixes[$target] = '/build'
    if (!$SkipBuild) {
        $flags = @()
        if ($savedFlags) { $flags += $savedFlags.Split([char]31) }
        elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Trim() -split '\s+' }
        foreach ($p in $prefixes.Keys) {
            $flags += "--remap-path-prefix=$p=$($prefixes[$p])"
        }
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
        cargo build --release --locked -p roco-board --target-dir $target
        if ($LASTEXITCODE) { throw '单文件构建失败' }
    }
    $exe = Join-Path $target 'release/RocoBoard.exe'
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw '请先执行完整打包，确保使用路径脱敏的构建缓存。' }
    $bytes = [IO.File]::ReadAllBytes($exe)
    foreach ($offset in -1,0,1) {
        # Check narrow strings and both possible offsets of UTF-16LE strings.
        $content = if ($offset -lt 0) { [Text.Encoding]::UTF8.GetString($bytes) }
                   else { [Text.Encoding]::Unicode.GetString($bytes, $offset, $bytes.Length - $offset) }
        foreach ($p in $prefixes.Keys) {
            foreach ($path in $p,$p.Replace('\','/')) {
                if ($content.Contains($path, [StringComparison]::OrdinalIgnoreCase)) {
                    throw '成品中存在本机构建路径，已中止打包。'
                }
            }
        }
    }
    Get-Item -LiteralPath $exe
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $savedFlags
    Pop-Location
}
