# Simulazione di crash: avvia una compressione, uccide l'app a metà e verifica
# che al riavvio il file riparta dall'inizio senza lasciare video corrotti.
# Vive fuori da build\crashtest perche' lo script ripulisce quella cartella.
$ErrorActionPreference = 'Stop'

$root = 'C:\Users\Moli\Desktop\MoliCompressor'
$work = Join-Path $root 'build\crashtest'
$cfgDir = Join-Path $env:APPDATA 'com.moli.molicompressor'
$exe = Join-Path $root 'src-tauri\target\release\molicompressor.exe'
$ffmpeg = Join-Path $root 'resources\ffmpeg.exe'
$ffprobe = Join-Path $root 'resources\ffprobe.exe'
$src = Join-Path $work 'src\clip.mp4'
$outDir = Join-Path $work 'out'
$output = Join-Path $outDir 'clip.mp4'
$partial = Join-Path $outDir '.moli-part-clip.mp4'
$log = Join-Path $work 'report.txt'
$settingsFile = Join-Path $cfgDir 'settings.json'
$sessionFile = Join-Path $cfgDir 'session.json'
$settingsBackup = Join-Path $root 'build\crashtest-settings.backup.json'

function Write-Report($text) {
  $line = "$([DateTime]::Now.ToString('HH:mm:ss')) $text"
  Write-Host $line
  Add-Content -LiteralPath $log -Value $line
}

function Stop-App($process, $label) {
  # /T porta giù anche FFmpeg, come farebbe uno spegnimento vero.
  & taskkill /PID $process.Id /T /F 2>&1 | Out-Null
  Start-Sleep -Milliseconds 800
  Write-Report "$label killed (pid $($process.Id)), still running: $([bool](Get-Process -Id $process.Id -ErrorAction SilentlyContinue))"
}

if ((Test-Path -LiteralPath $settingsFile) -and -not (Test-Path -LiteralPath $settingsBackup)) {
  Copy-Item -LiteralPath $settingsFile -Destination $settingsBackup -Force
}
Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path (Join-Path $work 'src'), $outDir, $cfgDir | Out-Null
Write-Report "work dir: $work"

Remove-Item -LiteralPath $sessionFile -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath (Join-Path $cfgDir 'session.json.tmp') -Force -ErrorAction SilentlyContinue

$settings = @{
  outputDir = $outDir
  presetId  = 'max'
  cpuMode   = 'max'
  gpuMode   = 'cpu'
  custom    = @{ speed = 'fast' }
} | ConvertTo-Json -Depth 4
# UTF8 senza BOM: serde_json rifiuta un BOM.
[System.IO.File]::WriteAllText($settingsFile, $settings, (New-Object System.Text.UTF8Encoding($false)))
Write-Report 'settings: preset max, gpuMode cpu, speed fast'

# Clip di 90 s a 720p30 con audio: abbastanza lunga da essere interrotta a metà.
$started = Get-Date
& $ffmpeg -hide_banner -loglevel error -y -f lavfi -i 'testsrc2=size=1280x720:rate=30' `
  -f lavfi -i 'sine=frequency=440:sample_rate=48000' -t 90 `
  -c:v libx264 -preset ultrafast -crf 16 -pix_fmt yuv420p -c:a aac -b:a 128k $src
if ($LASTEXITCODE -ne 0) { throw 'test clip generation failed' }
Write-Report ("source clip: {0:N1} MB in {1:N1}s" -f ((Get-Item -LiteralPath $src).Length / 1MB), ((Get-Date) - $started).TotalSeconds)
$srcSize = (Get-Item -LiteralPath $src).Length

# Coda salvata come se l'app fosse già in mezzo al file: e' lo stato che un
# crash lascia su disco (running_item valorizzato + elemento "running").
$item = @{
  id       = 'crash-1'
  input    = $src
  rel      = 'clip.mp4'
  output   = $output
  kind     = 'video'
  status   = 'running'
  progress = 0.35
  srcSize  = $srcSize
  width    = 1280
  height   = 720
  fps      = 30
  duration = 90
  startedAt = 0
}
$session = @{
  version     = 1
  outputDir   = $outDir
  presetId    = 'max'
  savedAt     = 0
  runningItem = 'crash-1'
  items       = @($item)
} | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($sessionFile, $session, (New-Object System.Text.UTF8Encoding($false)))
Write-Report 'seeded session.json: one interrupted item, running_item = crash-1 (auto-resume expected)'

# ---------------------------------------------------------------- run 1
$app = Start-Process -FilePath $exe -PassThru
Write-Report "app started (pid $($app.Id))"
$deadline = (Get-Date).AddSeconds(90)
$maxPartial = 0
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 400
  if (Test-Path -LiteralPath $partial) {
    $maxPartial = (Get-Item -LiteralPath $partial).Length
    if ($maxPartial -gt 10MB) { break }
  }
}
if ($maxPartial -le 10MB) {
  Write-Report ("session now: {0}" -f (Get-Content -LiteralPath $sessionFile -Raw))
  Stop-App $app 'app'
  throw 'encode never started (no partial file)'
}
Write-Report ("encoding in progress: partial {0:N1} MB, final output exists: {1}" -f ($maxPartial / 1MB), (Test-Path -LiteralPath $output))

$saved = Get-Content -LiteralPath $sessionFile -Raw | ConvertFrom-Json
Write-Report ("session before kill: runningItem='{0}' status='{1}'" -f $saved.runningItem, $saved.items[0].status)

# ---------------------------------------------------------------- crash
Stop-App $app 'app'
$partialAfterKill = if (Test-Path -LiteralPath $partial) { (Get-Item -LiteralPath $partial).Length } else { 0 }
Write-Report ("after kill: partial {0:N1} MB present={1}, final output exists={2}" -f ($partialAfterKill / 1MB), (Test-Path -LiteralPath $partial), (Test-Path -LiteralPath $output))
$saved = Get-Content -LiteralPath $sessionFile -Raw | ConvertFrom-Json
Write-Report ("session after kill: runningItem='{0}' status='{1}' progress={2}" -f $saved.runningItem, $saved.items[0].status, $saved.items[0].progress)
if (Test-Path -LiteralPath $output) { throw 'a final output file existed while the encode was still running' }

# ---------------------------------------------------------------- run 2
$restart = Get-Date
$app2 = Start-Process -FilePath $exe -PassThru
Write-Report "app restarted (pid $($app2.Id)): waiting for the interrupted file to restart from zero"

$deadline = (Get-Date).AddSeconds(300)
$samples = 0
$firstSample = $null
$maxSeen = 0
$done = $false
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 500
  $nowPartial = if (Test-Path -LiteralPath $partial) { (Get-Item -LiteralPath $partial).Length } else { 0 }
  if ($nowPartial -gt $maxSeen) { $maxSeen = $nowPartial }
  if ($samples -lt 14) {
    $samples += 1
    if ($null -eq $firstSample -and $nowPartial -gt 0) { $firstSample = $nowPartial }
    Write-Report ("  t+{0,5:N1}s partial {1:N2} MB final={2}" -f ((Get-Date) - $restart).TotalSeconds, ($nowPartial / 1MB), (Test-Path -LiteralPath $output))
  }
  if (Test-Path -LiteralPath $output) { $done = $true; break }
}
Write-Report ("restart result: final output exists={0} after {1:N1}s, first partial sample={2:N2} MB, max partial={3:N2} MB" -f $done, ((Get-Date) - $restart).TotalSeconds, ($firstSample / 1MB), ($maxSeen / 1MB))
if (-not $done) { Stop-App $app2 'app'; throw 'restarted encode never produced a final file' }

Start-Sleep -Seconds 2
Write-Report ("after completion: partial exists={0}, output {1:N1} MB" -f (Test-Path -LiteralPath $partial), ((Get-Item -LiteralPath $output).Length / 1MB))
$saved = Get-Content -LiteralPath $sessionFile -Raw | ConvertFrom-Json
Write-Report ("session after completion: runningItem='{0}' status='{1}' progress={2} outSize={3}" -f $saved.runningItem, $saved.items[0].status, $saved.items[0].progress, $saved.items[0].outSize)

# Verifica reale del file prodotto.
$probe = & $ffprobe -v error -print_format json -show_format -show_streams $output | Out-String
$info = $probe | ConvertFrom-Json
$video = $info.streams | Where-Object { $_.codec_type -eq 'video' } | Select-Object -First 1
Write-Report ("ffprobe: duration={0:N2}s video={1} {2}x{3} audio streams={4}" -f [double]$info.format.duration, $video.codec_name, $video.width, $video.height, @($info.streams | Where-Object { $_.codec_type -eq 'audio' }).Count)

$decodeErrors = (& $ffmpeg -v error -i $output -f null - 2>&1 | Out-String).Trim()
Write-Report ("full decode errors: {0}" -f ($(if ($decodeErrors) { $decodeErrors } else { 'none' })))

Stop-App $app2 'app'

# Ripristina l'ambiente com'era.
if (Test-Path -LiteralPath $settingsBackup) {
  Copy-Item -LiteralPath $settingsBackup -Destination $settingsFile -Force
  Write-Report 'settings.json restored'
}
Remove-Item -LiteralPath $sessionFile -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath (Join-Path $cfgDir 'session.json.tmp') -Force -ErrorAction SilentlyContinue
Write-Report 'session.json removed (clean state)'
Write-Report 'DONE'
