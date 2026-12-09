# Read-only synthetic comparison on the same Windows CI runner.
# Never start normal production mode or copy a real device database.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Candidate,
      [Parameter(Mandatory)][string]$Output,
      [ValidateRange(3,10)][int]$Repeats=3)
$ErrorActionPreference='Stop'
if($env:GITHUB_REPOSITORY -and $env:GITHUB_REPOSITORY -ne 'tamnv2/pickfacedamage1291'){throw 'Scope mismatch'}
$Candidate=(Resolve-Path -LiteralPath $Candidate).Path
$work=Join-Path ([IO.Path]::GetTempPath()) ('pfd227-benchmark-'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$zip=Join-Path $work 'baseline.zip'
$baselineUrl='https://github.com/tamnv2/pickfacedamage1291/releases/download/v2.2.5/PickfaceDamage1291-win-x64-v2.2.5.zip'
Invoke-WebRequest -Uri $baselineUrl -OutFile $zip -TimeoutSec 90
$expected='12f2d143c896bd596c3ff172e3c35f84cd8fb5b89cf692e0fda4ba65500f004c'
if((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expected){throw 'Baseline digest mismatch'}
$baseDir=Join-Path $work 'baseline'
Expand-Archive -LiteralPath $zip -DestinationPath $baseDir
$files=@(Get-ChildItem -LiteralPath $baseDir -Recurse -File)
if($files.Count -ne 1 -or $files[0].Name -ne 'PickfaceDamage1291.exe'){throw 'Unexpected baseline package'}
$baseline=$files[0].FullName
function Measure-Run([string]$exe,[string]$version,[string]$mode,[int]$iteration){
 $dir=Join-Path $work ([guid]::NewGuid().ToString('N'))
 New-Item -ItemType Directory -Path $dir | Out-Null
 $result=Join-Path $dir 'result.json'
 if($mode -eq 'selftest'){$target=Join-Path $dir 'fixture';$result=Join-Path $target 'result.json';$arg='--self-test'}
 else{$target=$result;$arg='--webview-self-test'}
 $timer=[Diagnostics.Stopwatch]::StartNew()
 $proc=Start-Process -FilePath $exe -ArgumentList @($arg,('"'+$target+'"')) -PassThru
 $null=$proc.Handle
 $peak=0L;$private=0L;$threads=0
 try {
  while(!$proc.WaitForExit(50)){
   if($timer.Elapsed.TotalSeconds -gt 60){$proc.Kill();throw "$mode timed out"}
   try{$proc.Refresh();$peak=[Math]::Max($peak,$proc.PeakWorkingSet64);$private=[Math]::Max($private,$proc.PrivateMemorySize64);$threads=[Math]::Max($threads,$proc.Threads.Count)}catch{}
  }
  $timer.Stop()
  if($proc.ExitCode -ne 0){throw "$mode version $version exit $($proc.ExitCode)"}
  $cpu=$null
  try{$cpu=[Math]::Round($proc.TotalProcessorTime.TotalMilliseconds,2)}catch{}
  $r=Get-Content -LiteralPath $result -Raw | ConvertFrom-Json
  $actual=if($mode -eq 'selftest'){$r.version}else{$r.dom.version}
  if($r.ok -ne $true -or $r.live_writes -ne $false -or $actual -ne $(if($mode -eq 'selftest'){$version}else{'v'+$version})){throw 'Synthetic receipt invalid'}
  [pscustomobject]@{version=$version;mode=$mode;iteration=$iteration;elapsed_ms=[Math]::Round($timer.Elapsed.TotalMilliseconds,2);cpu_ms=$cpu;peak_working_set_bytes=$(if($peak -gt 0){$peak}else{$null});sampled_private_bytes=$(if($private -gt 0){$private}else{$null});sampled_threads=$(if($threads -gt 0){$threads}else{$null})}
 } finally {$proc.Dispose()}
}
function Percentile($values,[double]$q){
 $v=@($values | Where-Object {$null -ne $_} | Sort-Object)
 if($v.Count -eq 0){return $null}
 $i=($v.Count-1)*$q;$lo=[int][Math]::Floor($i);$hi=[int][Math]::Ceiling($i)
 [Math]::Round(([double]$v[$lo]+($i-$lo)*([double]$v[$hi]-[double]$v[$lo])),2)
}
$rows=@()
foreach($mode in @('selftest','webview')){
 for($i=1;$i -le $Repeats;$i++){
  if($i%2 -eq 1){$rows+=Measure-Run $baseline '2.2.5' $mode $i;$rows+=Measure-Run $Candidate '2.2.7' $mode $i}
  else{$rows+=Measure-Run $Candidate '2.2.7' $mode $i;$rows+=Measure-Run $baseline '2.2.5' $mode $i}
 }
}
$groups=@($rows | Group-Object version,mode | ForEach-Object {
 $x=@($_.Group)
 [pscustomobject]@{version=$x[0].version;mode=$x[0].mode;n=$x.Count;elapsed_median_ms=(Percentile $x.elapsed_ms 0.5);elapsed_p95_ms=(Percentile $x.elapsed_ms 0.95);cpu_median_ms=(Percentile $x.cpu_ms 0.5);working_set_median_bytes=(Percentile $x.peak_working_set_bytes 0.5);private_median_bytes=(Percentile $x.sampled_private_bytes 0.5);threads_median=(Percentile $x.sampled_threads 0.5)}
})
$report=[ordered]@{schema=1;scope='synthetic_same_runner_only';live_writes=$false;field_acceptance='NOT_ASSESSED';baseline_zip_sha256=$expected;baseline_exe_bytes=(Get-Item -LiteralPath $baseline).Length;candidate_exe_bytes=(Get-Item -LiteralPath $Candidate).Length;candidate_exe_sha256=(Get-FileHash -LiteralPath $Candidate -Algorithm SHA256).Hash.ToLowerInvariant();repeats=$Repeats;limitations=@('Synthetic SQLite/outbox/export and native DOM handshake only; no production data or live Gateway latency.','No actual cold cache reset, no idle/tray shift or company network test.','Process metrics exclude WebView2 child processes; sampling can miss very short runs.');groups=$groups;samples=$rows}
$json=$report|ConvertTo-Json -Depth 8
[IO.File]::WriteAllText([IO.Path]::GetFullPath($Output),$json)
Write-Output $json
