#Requires -Version 5.1
param([Parameter(Mandatory)][string]$Path)
$ErrorActionPreference = 'Stop'
$expected = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'release.sha256')).Trim()
if ($expected -notmatch '^[a-f0-9]{64}$') { throw 'Invalid wpcap release fingerprint.' }
if (!(Test-Path -LiteralPath $Path -PathType Leaf)) { throw "Missing project DLL: $Path" }
$item = Get-Item -LiteralPath $Path -Force
if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Unexpected link: $Path" }
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $stream = [IO.File]::OpenRead($item.FullName)
    try { $hash = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
    finally { $stream.Dispose() }
} finally { $sha.Dispose() }
if ($hash -ne $expected) { throw "Project DLL mismatch: $Path (SHA256 $hash)" }
$hash
