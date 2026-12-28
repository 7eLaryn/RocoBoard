#Requires -Version 7.0
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$SourceOnly,
    [string]$ExportTo,
    [string]$ToolboxDll
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$dist = Join-Path $root 'dist'
if ($ToolboxDll) {
    if ($SourceOnly) { throw '-SourceOnly 只导出源码，不接收 DLL。' }
    $ToolboxDll = (Resolve-Path -LiteralPath $ToolboxDll).Path
    $null = & "$root/native/wpcap/check.ps1" -Path $ToolboxDll
}
if ($SourceOnly -and $SkipBuild) { throw '请选择 -SourceOnly 或 -SkipBuild 之一。' }
if ($ExportTo) {
    $ExportTo = [IO.Path]::GetFullPath($ExportTo, $PWD.Path)
    if (Test-Path -LiteralPath $ExportTo) { throw '导出目录已存在，请选择新目录，避免覆盖未提交的修改。' }
    for ($parent = [IO.Directory]::GetParent($ExportTo); $parent; $parent = $parent.Parent) {
        if (Test-Path -LiteralPath (Join-Path $parent.FullName '.git')) {
            throw '请导出到已有 Git 仓库之外的独立目录，避免带入历史。'
        }
    }
}

function Write-DependencyNotices($Metadata, [string]$Path) {
    # Follow the application graph, omitting workspace code and dev-only edges.
    $nodes = @{}
    foreach ($node in $Metadata.resolve.nodes) { $nodes[$node.id] = $node }
    $app = $Metadata.packages | Where-Object { $_.name -eq 'roco-board' -and $_.id -in $Metadata.workspace_members }
    if (!$app) { throw 'Cargo metadata 中缺少 roco-board' }
    $pending = [Collections.Generic.Stack[string]]::new()
    $seen = [Collections.Generic.HashSet[string]]::new()
    $pending.Push($app.id)
    while ($pending.Count) {
        $id = $pending.Pop()
        if (!$seen.Add($id)) { continue }
        foreach ($edge in $nodes[$id].deps) {
            if ($edge.dep_kinds.Where({ $_.kind -ne 'dev' }, 'First').Count) { $pending.Push($edge.pkg) }
        }
    }
    $deps = @($Metadata.packages | Where-Object { $seen.Contains($_.id) -and $_.id -notin $Metadata.workspace_members } | Sort-Object name,version)
    $issues = [Collections.Generic.List[string]]::new()
    $texts = [Collections.Generic.Dictionary[string,int]]::new([StringComparer]::Ordinal)
    $index = [Text.StringBuilder]::new()
    foreach ($dep in $deps) {
        $dir = Split-Path -Parent $dep.manifest_path
        $label = "$($dep.name) $($dep.version)"
        $license = if ($dep.license) { $dep.license } else { 'See license file' }
        $url = if ($dep.repository -match '^https?://') { $dep.repository } else { "https://crates.io/crates/$($dep.name)/$($dep.version)" }
        [void]$index.AppendLine("$label | $license | $url")
        $files = @(Get-ChildItem -LiteralPath $dir -File | Where-Object {
            $_.Name -match '^(LICEN[CS]ES?|COPYING|COPYRIGHT|NOTICE|UNLICENSE)([._-].*)?$'
        })
        if ($dep.license_file) {
            $declared = Join-Path $dir $dep.license_file
            if (Test-Path -LiteralPath $declared -PathType Leaf) { $files += Get-Item -LiteralPath $declared }
            else { $issues.Add("$label - declared license file missing") }
        } elseif (!$dep.license) { $issues.Add("$label - missing license declaration") }
        $hasLicense = $false
        foreach ($file in ($files | Sort-Object FullName -Unique)) {
            $body = [IO.File]::ReadAllText($file.FullName)
            if ([string]::IsNullOrWhiteSpace($body)) { continue }
            if ($file.Name -notmatch '^(NOTICE|COPYRIGHT)') { $hasLicense = $true }
            if (!$texts.ContainsKey($body)) { $texts.Add($body, $texts.Count + 1) }
            [void]$index.AppendLine("    $($file.Name) -> [$($texts[$body])]")
        }
        if (!$hasLicense) { $issues.Add("$label - license text not found in package root") }
    }
    $writer = [IO.StreamWriter]::new($Path, $false, [Text.UTF8Encoding]::new($false))
    try {
        $writer.WriteLine("RocoBoard | Third-party dependency notices | $target | $($deps.Count) packages")
        $writer.WriteLine('Includes build dependencies. Verify bundled components and missing texts before distribution.')
        $writer.WriteLine('The dashboard text input adapts GPUI examples/input.rs for search and numeric settings.')
        foreach ($issue in $issues) { $writer.WriteLine("REVIEW | $issue") }
        $writer.WriteLine()
        $writer.WriteLine($index.ToString())
        foreach ($item in ($texts.GetEnumerator() | Sort-Object Value)) {
            $writer.WriteLine("======== [$($item.Value)] ========")
            $writer.WriteLine($item.Key)
        }
    } finally { $writer.Dispose() }
    if ($issues.Count) { Write-Warning "第三方声明有 $($issues.Count) 项待核对，详见 THIRD-PARTY-NOTICES.txt 中的 REVIEW。" }
}

function Get-SourceEntries {
    $entries = @(Get-Content -LiteralPath (Join-Path $PSScriptRoot 'source-files.txt') | Where-Object { $_ -and !($_.StartsWith('#')) })
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $allowed = '^(\.gitignore|Cargo\.toml|Cargo\.lock|rust-toolchain\.toml|README\.md|THIRD_PARTY\.md|LICENSE(-[A-Z0-9.]+)?|compat/toolbox\.json|docs/([a-z0-9-]+\.md|images/[a-z0-9-]+\.png)|tools/([a-z0-9-]+\.ps1|source-files\.txt)|crates/[a-z0-9-]+/(Cargo\.toml|build\.rs|(src|tests)/([a-z0-9_-]+/)*[a-z0-9_-]+\.rs))$'
    foreach ($entry in $entries) {
        $component = $entry -cmatch '^native/wpcap/(README\.md|build\.sh|wpcap_raw\.c|release\.sha256|check\.ps1)$'
        if ((!$component -and $entry -cnotmatch $allowed) -or !$seen.Add($entry)) { throw "非法或重复的发布清单条目 $entry" }
        $path = $root
        foreach ($part in $entry.Split('/')) {
            $path = Join-Path $path $part
            if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) {
                throw "发布目录或文件不可使用链接 $entry"
            }
        }
        if ($entry -cmatch '^docs/images/[a-z0-9-]+\.png$') {
            # Only reviewed README screenshots may be binary. They must be real PNGs, not renamed data.
            $info = Get-Item -LiteralPath $path
            if ($info.Length -lt 8 -or $info.Length -gt 2MB) { throw "发布图片大小异常 $entry" }
            $magic = [IO.File]::ReadAllBytes($path)
            if ([BitConverter]::ToString($magic, 0, 8) -ne '89-50-4E-47-0D-0A-1A-0A') {
                throw "发布图片不是有效 PNG $entry"
            }
        } else {
            $content = [IO.File]::ReadAllText($path, [Text.UTF8Encoding]::new($false,$true))
            if ($content.Contains([char]0) -or $content -match '(?i)[a-z]:[\\/]+Users[\\/]+[^\\/\s]+|-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----|(?:ghp_|sk-)[A-Za-z0-9_-]{32,}') {
                throw "发布文件可能含本机路径、密钥或二进制内容 $entry"
            }
        }
    }
    foreach ($file in Get-ChildItem -LiteralPath (Join-Path $root 'crates') -File -Recurse) {
        $name = [IO.Path]::GetRelativePath($root, $file.FullName).Replace('\','/')
        if (($file.Extension -eq '.rs' -or $file.Name -eq 'Cargo.toml') -and !$seen.Contains($name)) {
            throw "新源码尚未审核，请检查 tools/source-files.txt 中是否需要加入 $name"
        }
    }
    if (!($entries -match '^LICENSE($|-)')) {
        Write-Warning '尚未选定项目许可证，本次输出仅作发布前审查。'
    }
    return $entries
}

function Write-SourceArchive([string]$Path, [string[]]$Entries, [string]$Notices) {
    $zip = [IO.Compression.ZipFile]::Open($Path, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in ($Entries | Sort-Object)) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $root $name), $name)
        }
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $Notices, 'THIRD-PARTY-NOTICES.txt')
    } finally { $zip.Dispose() }
}

Push-Location -LiteralPath $root
try {
    $sources = @(Get-SourceEntries)
    if (!$SourceOnly) { $exe = & "$PSScriptRoot/build-release.ps1" -SkipBuild:$SkipBuild }
    $json = cargo metadata --format-version 1 --locked --filter-platform $target
    if ($LASTEXITCODE) { throw '读取 Cargo 依赖图失败' }
    $metadata = $json | ConvertFrom-Json -AsHashtable
    [void][IO.Directory]::CreateDirectory($dist)
    $prefix = Join-Path $dist ('.' + [guid]::NewGuid().ToString('N') + '-')
    $names = @('RocoBoard-source.zip','THIRD-PARTY-NOTICES.txt')
    if (!$SourceOnly) { $names += 'RocoBoard.exe' }
    if ($ToolboxDll) { $names += 'wpcap.dll' }
    $destinations = @{}
    try {
        if (!$SourceOnly) { [IO.File]::Copy($exe.FullName, $prefix + 'RocoBoard.exe') }
        if ($ToolboxDll) {
            [IO.File]::Copy($ToolboxDll, $prefix + 'wpcap.dll')
            $null = & "$root/native/wpcap/check.ps1" -Path ($prefix + 'wpcap.dll')
        }
        Write-DependencyNotices $metadata ($prefix + 'THIRD-PARTY-NOTICES.txt')
        Write-SourceArchive ($prefix + 'RocoBoard-source.zip') $sources ($prefix + 'THIRD-PARTY-NOTICES.txt')
        if ($ExportTo) {
            [IO.Compression.ZipFile]::ExtractToDirectory($prefix + 'RocoBoard-source.zip', $ExportTo)
        }
        foreach ($name in $names) {
            $folder = if ($name -eq 'wpcap.dll') { Join-Path $dist 'toolbox' } else { $dist }
            [void][IO.Directory]::CreateDirectory($folder)
            $destinations[$name] = Join-Path $folder $name
            [IO.File]::Move($prefix + $name, $destinations[$name], $true)
        }
    } finally {
        foreach ($name in $names) { [IO.File]::Delete($prefix + $name) }
    }
    foreach ($name in $names) { Get-Item -LiteralPath $destinations[$name] }
} finally { Pop-Location }
