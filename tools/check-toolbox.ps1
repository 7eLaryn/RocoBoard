#Requires -Version 5.1
<#
.SYNOPSIS
Compare the two public catalog views exposed by a running local toolbox, or a local snapshot.
.DESCRIPTION
The version in a snapshot must be supplied explicitly to check it or produce a candidate.
ReportPath and CandidatePath point to NEW JSON files. The checked-in baseline never changes.
On drift the command still fails after writing any requested reports and valid candidate.
#>
[CmdletBinding()]
param(
    [string]$Root,
    [string]$Snapshot,
    [ValidateRange(1,65535)][int]$Port=4939,
    [ValidatePattern('^\d+\.\d+\.\d+$')][string]$SnapshotVersion,
    [string]$ReportPath,
    [string]$CandidatePath
)
$ErrorActionPreference='Stop'
$project=Split-Path -Parent $PSScriptRoot
$baselinePath=Join-Path $project 'compat/toolbox.json'
$workspace=Split-Path -Parent $project
if (!$Root) {
    $Root=if ([IO.Directory]::Exists("$workspace/维护/运行环境/3-战斗看板") -and (Split-Path -Leaf $project) -eq 'rust') {
        Join-Path $workspace '维护/运行环境'
    } elseif ((Split-Path -Leaf $project) -eq 'rust' -and [IO.Directory]::Exists("$workspace/3-战斗看板")) {
        $workspace
    } elseif ([IO.Directory]::Exists("$project/resources/tables")) {
        $project
    } elseif ($env:LOCALAPPDATA) {
        Join-Path $env:LOCALAPPDATA 'RocoBoard'
    } else {
        $project
    }
}
$Root=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Root)
if ($Snapshot) {
    $Snapshot=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Snapshot)
} elseif ($SnapshotVersion) {
    throw '-SnapshotVersion 只用于 -Snapshot 指定的离线目录。'
}
if ($CandidatePath -and $Snapshot -and !$SnapshotVersion) {
    throw '生成离线候选需要用 -SnapshotVersion 标明实际版本。'
}

function Resolve-NewJson([string]$Path) {
    if (!$Path) { return }
    $target=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    if ([IO.Path]::GetExtension($target) -ine '.json' -or $target -eq $baselinePath -or (Test-Path -LiteralPath $target)) {
        throw '请指定新的 .json 文件。检查器不会覆盖基线或已有文件。'
    }
    return $target
}

function Write-NewJson([string]$Path, [string]$Json) {
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path))
    $stream=[IO.File]::Open($Path,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write)
    try {
        $bytes=[Text.Encoding]::UTF8.GetBytes($Json+[char]10)
        $stream.Write($bytes,0,$bytes.Length)
    } finally { $stream.Dispose() }
}

function ConvertFrom-CatalogJson([string]$Text) {
    # Windows PowerShell's ConvertFrom-Json lacks -AsHashtable. DeserializeObject
    # keeps numeric keys as strings and keeps one-element arrays as Object[].
    if ($PSVersionTable.PSVersion.Major -lt 7) {
        Add-Type -AssemblyName System.Web.Extensions
        $reader=[System.Web.Script.Serialization.JavaScriptSerializer]::new()
        $reader.MaxJsonLength=32MB
        $value=$reader.DeserializeObject($Text)
    } else {
        $value=$Text | ConvertFrom-Json -AsHashtable -NoEnumerate
    }
    if ($value -isnot [Collections.IDictionary]) { throw '需要 JSON 对象。' }
    return $value
}

function Read-JsonObject([string]$Path) {
    return ConvertFrom-CatalogJson ([IO.File]::ReadAllText($Path))
}

function Get-ListenerVersion {
    $owners=@(Get-NetTCPConnection -LocalPort $Port -State Listen |
        Where-Object { $_.LocalAddress -in '127.0.0.1','0.0.0.0','::' } |
        Select-Object -ExpandProperty OwningProcess -Unique)
    if ($owners.Count -ne 1 -or (Get-Process -Id $owners[0]).ProcessName -notmatch '^洛克工具箱_v(\d+\.\d+\.\d+)_Windows$') {
        throw '端口所属程序名称与工具箱不匹配。'
    }
    return $Matches[1]
}

function Read-Catalog([string]$Api, [string]$Name) {
    if ($Snapshot) { return Read-JsonObject (Join-Path $Snapshot $Name) }
    Add-Type -AssemblyName System.Net.Http
    $handler=[System.Net.Http.HttpClientHandler]::new()
    $handler.UseProxy=$false
    $handler.AllowAutoRedirect=$false
    $handler.UseCookies=$false
    $client=[System.Net.Http.HttpClient]::new($handler)
    try {
        $client.Timeout=[TimeSpan]::FromSeconds(15)
        $client.MaxResponseContentBufferSize=32MB
        $bytes=$client.GetByteArrayAsync("http://127.0.0.1:$Port/api/$Api").GetAwaiter().GetResult()
        return ConvertFrom-CatalogJson ([Text.Encoding]::UTF8.GetString($bytes).TrimStart([char]0xFEFF))
    } finally { $client.Dispose() }
}

# Canonical UTF-8 without BOM, NFC names, tab-separated columns, ordinal sort, LF between rows.
# A form key also records the owning handbook ID. Do not include status, collection or raw fields.
function Get-CatalogDigest([string[]]$Lines) {
    [Array]::Sort($Lines,[StringComparer]::Ordinal)
    $bytes = [Text.Encoding]::UTF8.GetBytes($Lines -join [char]10)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','').ToLowerInvariant() }
    finally { $sha.Dispose() }
}

function Get-NameKey($Row, [string]$Field) {
    $id = $Row[$Field]
    $name = $Row['name']
    if (($id -isnot [long] -and $id -isnot [int]) -or $id -lt 0 -or
        $name -isnot [string] -or [string]::IsNullOrWhiteSpace($name) -or $name -match '[\t\r\n]') {
        throw "目录中 $Field 或名称字段无效。"
    }
    return "$id"+[char]9+$name.Normalize()
}

function Get-Summary($Book, $Options) {
    if ($Book.handbook -isnot [array] -or !$Book.handbook.Count) { throw '图鉴列表为空或格式已更改。' }
    $entries = [Collections.Generic.List[string]]::new()
    $formKeys = [Collections.Generic.List[string]]::new()
    $entryIds = [Collections.Generic.HashSet[long]]::new()
    $formIds = [Collections.Generic.HashSet[long]]::new()
    foreach ($entry in $Book.handbook) {
        $entries.Add((Get-NameKey $entry 'handbookId'))
        if (!$entryIds.Add($entry.handbookId)) { throw '图鉴条目 ID 重复。' }
        if ($entry.forms -isnot [array] -or !$entry.forms.Count) { throw '图鉴形态列表为空或格式已更改。' }
        foreach ($form in $entry.forms) {
            $formKeys.Add([string]$entry.handbookId+[char]9+(Get-NameKey $form 'petbaseId'))
            [void]$formIds.Add($form.petbaseId)
        }
    }
    $counts = [ordered]@{entries=$entries.Count; forms=$formKeys.Count; uniqueForms=$formIds.Count}
    $digests = [ordered]@{entries=Get-CatalogDigest $entries; forms=Get-CatalogDigest $formKeys}
    foreach ($field in 'natures','medals','types','bloods') {
        $rows = $Options[$field]
        if ($rows -isnot [array] -or !$rows.Count) { throw "目录 $field 为空或格式已更改。" }
        $ids = [Collections.Generic.HashSet[long]]::new()
        $keys = foreach ($row in $rows) {
            Get-NameKey $row 'id'
            if (!$ids.Add($row.id)) { throw "目录 $field 的 ID 重复。" }
        }
        $counts[$field] = $rows.Count
        $digests[$field] = Get-CatalogDigest $keys
    }
    [ordered]@{counts=$counts; sha256=$digests}
}

function Test-LocalTables($Book, $Options, $Report) {
    $tables=Join-Path $Root 'resources/tables'
    if (![IO.Directory]::Exists($tables)) { $tables=Join-Path $Root '4-协议分析/提取记录/config/tables' }
    foreach ($table in 'petbase','medal','nature') {
        $path=Join-Path $tables "$table.json"
        if (![IO.File]::Exists($path)) { $Report.skippedTables+=@($table); continue }
        $map=Read-JsonObject $path
        $bad=0
        if ($table -eq 'petbase') {
            foreach ($entry in $Book.handbook) {
                foreach ($form in $entry.forms) {
                    if ($map[[string]$form.petbaseId].n -cne $form.name) { $bad++ }
                }
            }
            $Report.check.formNameMismatches=$bad
            if ($bad) { $Report.review+='formNames' }
        } else {
            foreach ($row in $Options[$table+'s']) {
                $item=$map[[string]$row.id]
                if ($table -eq 'medal') { $item=$item.name }
                if ($item -cne $row.name) { $bad++ }
            }
            $Report.check[$table+'NameMismatches']=$bad
            if ($bad) { $Report.review+=$table }
        }
    }
}

$ReportPath=Resolve-NewJson $ReportPath
$CandidatePath=Resolve-NewJson $CandidatePath
if ($ReportPath -and $ReportPath -eq $CandidatePath) { throw '报告与候选基线须分别保存。' }
$report=[ordered]@{
    source=if($Snapshot){'snapshot'}else{'loopback'}
    baseline=$null; processNameVersion=$null; observedVersion=$null; versionChecked=$false
    expectedCounts=$null; counts=$null; changedCatalogs=@()
    check=[ordered]@{}; skippedTables=@(); review=@()
}
# Do not include exceptions or raw API values in diagnostics, even for invalid JSON.
$stage='baseline'
try {
    $baseline=Read-JsonObject $baselinePath
    if ($baseline.version -notmatch '^\d+\.\d+\.\d+$') { throw '版本无效。' }
    $report.baseline=$baseline.version
    $report.expectedCounts=$baseline.counts
    $stage='listener'
    if ($Snapshot) {
        if ($SnapshotVersion) { $report.observedVersion=$SnapshotVersion }
    } else {
        $report.processNameVersion=Get-ListenerVersion
        $report.observedVersion=$report.processNameVersion
    }
    $report.versionChecked=[bool]$report.observedVersion
    if ($report.versionChecked -and $report.observedVersion -cne $baseline.version) { $report.review+='version' }
    $stage='handbook'
    $book=Read-Catalog 'handbook' 'api_handbook.json'
    $stage='petOptions'
    $options=Read-Catalog 'v2/pet-options' 'api_v2_pet-options.json'
    $stage='catalogSchema'
    $summary=Get-Summary $book $options
    $report.counts=$summary.counts
    if ($book.sync -cne 'complete') { $report.review+='sync' }
    if ($book.total -ne $summary.counts.entries) { $report.review+='total' }
    if ($summary.counts.uniqueForms -ne $summary.counts.forms) { $report.review+='duplicateForms' }
    $canPropose=!($report.review | Where-Object { $_ -ne 'version' })
    foreach ($field in $summary.counts.Keys) {
        if ($summary.counts[$field] -ne $baseline.counts[$field]) { $report.review+=$field }
    }
    foreach ($field in $summary.sha256.Keys) {
        if ($summary.sha256[$field] -cne $baseline.sha256[$field]) {
            $report.changedCatalogs+=$field
            $report.review+="sha256.$field"
        }
    }
    $stage='tables'
    Test-LocalTables $book $options $report
    if ($CandidatePath -and $canPropose) {
        $stage='candidate'
        # Offline search/evolution counts are reviewed separately with local tables.
        $localChecks=[ordered]@{
            searchableNames=[int]$baseline.localChecks.searchableNames
            evolutionFamilies=[int]$baseline.localChecks.evolutionFamilies
        }
        $candidate=[ordered]@{version=$report.observedVersion; localChecks=$localChecks; counts=$summary.counts; sha256=$summary.sha256}
        Write-NewJson $CandidatePath ($candidate | ConvertTo-Json -Depth 4)
    }
} catch {
    $report.review+="error.$stage"
}
$json=$report | ConvertTo-Json -Depth 4
if ($ReportPath) { Write-NewJson $ReportPath $json }
$json
if ($report.review.Count) { throw "请复核工具箱兼容性。需检查 $($report.review -join ', ')" }
