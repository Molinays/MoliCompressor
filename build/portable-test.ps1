# Apre il portable 1.0.3 come farebbe l'utente e verifica che l'app parta.
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Moli\Desktop\MoliCompressor'
$target = Join-Path $root 'dist\MoliCompressor_1.0.3_portable.exe'
$built = Join-Path $root 'src-tauri\target\release\molicompressor.exe'

$before = @(Get-Process -Name MoliCompressor -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
"portable: {0:N1} MB" -f ((Get-Item -LiteralPath $target).Length / 1MB)

$started = Get-Date
$launcher = Start-Process -FilePath $target -PassThru
$deadline = (Get-Date).AddSeconds(180)
$app = $null
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 500
  $app = Get-Process -Name MoliCompressor -ErrorAction SilentlyContinue |
    Where-Object { $before -notcontains $_.Id -and $_.MainWindowTitle } |
    Select-Object -First 1
  if ($app) { break }
}
if (-not $app) { throw 'the portable executable did not open the app' }

"opened after {0:N1}s: pid={1} title='{2}'" -f ((Get-Date) - $started).TotalSeconds, $app.Id, $app.MainWindowTitle
"running from: {0}" -f $app.Path
$info = (Get-Item -LiteralPath $app.Path).VersionInfo
"version resource: product='{0}' file='{1}'" -f $info.ProductVersion, $info.FileVersion
$hashPortable = (Get-FileHash -LiteralPath $app.Path -Algorithm SHA256).Hash
$hashBuilt = (Get-FileHash -LiteralPath $built -Algorithm SHA256).Hash
"build embedded in the portable: {0}" -f ($hashPortable -eq $hashBuilt)

& taskkill /PID $app.Id /T /F 2>&1 | Out-Null
Start-Sleep -Seconds 1
"still running after close: {0}" -f [bool](Get-Process -Id $app.Id -ErrorAction SilentlyContinue)
