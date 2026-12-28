#Requires -Version 5.1
# Offline contract tests use synthetic data and an isolated copy of the checker and baseline.
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$trial=Join-Path ([IO.Path]::GetTempPath()) ('rocoboard-catalog-'+[guid]::NewGuid().ToString('N'))
$checker=Join-Path $trial 'tools/check-toolbox.ps1'
$fixture=Join-Path $trial 'compat/toolbox.json'
$candidate=Join-Path $trial 'candidate.json'
$reportPath=Join-Path $trial 'review.json'
$catalog=Join-Path $trial 'api_handbook.json'
$options=Join-Path $trial 'api_v2_pet-options.json'
$nature=Join-Path $trial 'resources/tables/nature.json'
$sample=[ordered]@{
    sync='complete'
    total=1
    handbook=@(@{
        handbookId=1; name='private-test-species'; status=10
        forms=@(@{petbaseId=101; name='private-test-alpha'},@{petbaseId=102; name='private-test-beta'})
    })
}
$opts=@{boxes='private-test-account'}
foreach ($field in 'medals','natures','types','bloods') {
    $opts[$field]=@(@{id=1; name="private-test-$field-A"},@{id=2; name="private-test-$field-B"})
}
# Both PowerShell engines must preserve a single-item array and UTF-8 text.
$opts.natures=@(@{id=1; name='private-test-测试'})
function Save-Fixtures {
    $sample | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $catalog -Encoding UTF8
    $opts | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $options -Encoding UTF8
}
function Invoke-TestCheck([string[]]$Expected, [hashtable]$Extra=@{}, [switch]$UnknownVersion) {
    if (!$UnknownVersion -and !$Extra.SnapshotVersion) { $Extra.SnapshotVersion='9.8.7' }
    if (Test-Path -LiteralPath $reportPath) { Remove-Item -LiteralPath $reportPath }
    $failed=$false
    try { $null = & $checker -Snapshot $trial -ReportPath $reportPath @Extra } catch { $failed=$true }
    if ($failed -ne [bool]$Expected.Count) { throw "检查退出状态与预期不符 $Expected" }
    $text=Get-Content -LiteralPath $reportPath -Raw -Encoding UTF8
    if ($text -match 'private-test') { throw '报告泄露测试数据。' }
    $r=$text | ConvertFrom-Json
    if ($UnknownVersion -eq $r.versionChecked) { throw '离线版本判定错误。' }
    foreach ($key in $Expected) {
        if ($key -notin $r.review) { throw "缺少差异 $key" }
    }
    if (!$Expected.Count -and $r.review.Count) { throw '意外的基线差异。' }
}

$null=New-Item -ItemType Directory -Path $trial
try {
    foreach ($dir in 'tools','compat','resources','resources/tables') {
        $null=New-Item -ItemType Directory -Path (Join-Path $trial $dir)
    }
    Copy-Item -LiteralPath "$PSScriptRoot/check-toolbox.ps1" -Destination $checker
    Copy-Item -LiteralPath "$PSScriptRoot/../compat/toolbox.json" -Destination $fixture
    Save-Fixtures
    Invoke-TestCheck @('entries','forms') @{CandidatePath=$candidate}
    $before=Get-Content $fixture -Raw -Encoding UTF8 | ConvertFrom-Json
    $after=Get-Content $candidate -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($before.localChecks.searchableNames -ne $after.localChecks.searchableNames -or
        $before.localChecks.evolutionFamilies -ne $after.localChecks.evolutionFamilies) {
        throw '生成候选时丢失了需人工核对的本地图鉴计数。'
    }
    if ((Get-Content $candidate -Raw) -match 'private-test') { throw '候选泄露测试数据。' }
    # Only the fixture in this test directory is replaced.
    Move-Item -LiteralPath $candidate -Destination $fixture -Force
    $known=(Get-FileHash -LiteralPath $fixture).Hash
    Invoke-TestCheck @()
    Invoke-TestCheck @() -UnknownVersion
    Invoke-TestCheck @('version') @{SnapshotVersion='9.8.8'}
    [array]::Reverse($sample.handbook[0].forms)
    [array]::Reverse($opts.medals)
    $sample.handbook[0].status=2
    $opts.boxes='private-test-other'
    Save-Fixtures
    Invoke-TestCheck @()
    $sample.handbook[0].forms[0].name='private-test-changed'
    foreach ($field in 'medals','natures','types','bloods') { $opts[$field][0].id=3 }
    Save-Fixtures
    Invoke-TestCheck @('sha256.forms','sha256.medals','sha256.natures','sha256.types','sha256.bloods')
    $sample.sync='loading'
    Save-Fixtures
    Invoke-TestCheck @('sync') @{CandidatePath=$candidate}
    $sample.sync='complete'
    $sample.handbook[0].forms[0].petbaseId=101
    Save-Fixtures
    Invoke-TestCheck @('duplicateForms') @{CandidatePath=$candidate}
    $sample.handbook[0].forms[0].petbaseId='private-test-invalid'
    Save-Fixtures
    Invoke-TestCheck @('error.catalogSchema') @{CandidatePath=$candidate}
    if (Test-Path -LiteralPath $candidate) { throw '不完整目录不应生成候选。' }
    $sample.handbook[0].forms[0].petbaseId=102
    Save-Fixtures
    '{}' | Set-Content -LiteralPath $nature
    Invoke-TestCheck @('nature')
    foreach ($argsForCheck in @(@{SnapshotVersion='9.8.7';CandidatePath=$fixture},@{ReportPath=$fixture},@{CandidatePath=$candidate})) {
        $blocked=$false
        try { $null = & $checker -Snapshot $trial @argsForCheck } catch { $blocked=$true }
        if (!$blocked -or (Get-FileHash -LiteralPath $fixture).Hash -ne $known -or (Test-Path -LiteralPath $candidate)) {
            throw '基线保护或离线候选版本检查失败。'
        }
    }
    '工具箱离线兼容性测试通过。已检查排序、字段变化、版本、资源表、脱敏和基线保护。'
} finally {
    foreach ($path in $checker,$fixture,$candidate,$reportPath,$catalog,$options,$nature) {
        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path }
    }
    foreach ($dir in 'tools','compat','resources/tables','resources','.') {
        $path=Join-Path $trial $dir
        if (Test-Path -LiteralPath $path -PathType Container) { [IO.Directory]::Delete($path,$false) }
    }
}
