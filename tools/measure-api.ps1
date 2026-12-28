#Requires -Version 7.0
param([ValidateRange(1,65535)][int]$Port=8787,[ValidateRange(10,2000)][int]$Samples=80)
$ErrorActionPreference='Stop'
$handler=[Net.Http.HttpClientHandler]::new()
$handler.AllowAutoRedirect=$false
$handler.UseProxy=$false
$client=[Net.Http.HttpClient]::new($handler)
$client.Timeout=[TimeSpan]::FromSeconds(12)
try {
 $base="http://127.0.0.1:$Port/api"
 $before=$client.GetStringAsync("$base/meta").GetAwaiter().GetResult()|ConvertFrom-Json
 foreach ($name in 'meta','overlay-state','list','wild'){
  $url="$base/$name"
  $elapsed=foreach($i in 1..($Samples+5)){
   $sw=[Diagnostics.Stopwatch]::StartNew()
   $length=$client.GetByteArrayAsync($url).GetAwaiter().GetResult().Length
   $sw.Stop()
   if($i -gt 5){$sw.Elapsed.TotalMilliseconds}
  }
  $sorted=@($elapsed|Sort-Object)
  [PSCustomObject]@{route=$name;bytes=$length;samples=$Samples;medianMs=[math]::Round($sorted[[math]::Floor($Samples*0.5)],3);p95Ms=[math]::Round($sorted[[math]::Ceiling($Samples*0.95)-1],3)}
 }
 $after=$client.GetStringAsync("$base/meta").GetAwaiter().GetResult()|ConvertFrom-Json
 if($after.version -ne $before.version){Write-Warning '采样时数据版本发生变化，请将本次结果按动态负载记录。'}
} finally { $client.Dispose() }