# Ricostruisce il portable 1.0.4 (app + FFmpeg + FFprobe in un solo .exe).
$ErrorActionPreference = 'Stop'

$root = 'C:\Users\Moli\Desktop\MoliCompressor'
$version = '1.0.4'
$work = Join-Path $root 'build\portable'
$pkg = Join-Path $work 'app'
$target = Join-Path $root "dist\MoliCompressor_${version}_portable.exe"
$exe = Join-Path $root 'src-tauri\target\release\molicompressor.exe'

Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $pkg | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $pkg 'MoliCompressor.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'resources\ffmpeg.exe') -Destination $pkg -Force
Copy-Item -LiteralPath (Join-Path $root 'resources\ffprobe.exe') -Destination $pkg -Force
Remove-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue

$sed = Join-Path $work 'portable.sed'
$content = @(
  '[Version]'
  'Class=IEXPRESS'
  'SEDVersion=3'
  '[Options]'
  'PackagePurpose=InstallApp'
  'ShowInstallProgramWindow=1'
  'HideExtractAnimation=1'
  'UseLongFileName=1'
  'InsideCompressed=1'
  'CAB_FixedSize=0'
  'CAB_ResvCodeSigning=0'
  'RebootMode=N'
  'InstallPrompt=%InstallPrompt%'
  'DisplayLicense=%DisplayLicense%'
  'FinishMessage=%FinishMessage%'
  'TargetName=%TargetName%'
  'FriendlyName=%FriendlyName%'
  'AppLaunched=%AppLaunched%'
  'PostInstallCmd=%PostInstallCmd%'
  'AdminQuietInstCmd=%AdminQuietInstCmd%'
  'UserQuietInstCmd=%UserQuietInstCmd%'
  'SourceFiles=SourceFiles'
  '[Strings]'
  'InstallPrompt='
  'DisplayLicense='
  'FinishMessage='
  "TargetName=$target"
  "FriendlyName=MoliCompressor $version Portable"
  'AppLaunched=MoliCompressor.exe'
  'PostInstallCmd=<None>'
  'AdminQuietInstCmd='
  'UserQuietInstCmd='
  'FILE0="MoliCompressor.exe"'
  'FILE1="ffmpeg.exe"'
  'FILE2="ffprobe.exe"'
  '[SourceFiles]'
  "SourceFiles0=$pkg"
  '[SourceFiles0]'
  '%FILE0%='
  '%FILE1%='
  '%FILE2%='
)
[System.IO.File]::WriteAllLines($sed, $content, [System.Text.UTF8Encoding]::new($false))

& "$env:WINDIR\System32\iexpress.exe" /N /Q $sed
$deadline = (Get-Date).AddSeconds(600)
while (-not (Test-Path -LiteralPath $target) -and (Get-Date) -lt $deadline) {
  Start-Sleep -Seconds 1
}
if (-not (Test-Path -LiteralPath $target)) { throw 'portable executable was not created' }
Start-Sleep -Seconds 2
$info = Get-Item -LiteralPath $target
while ($info.Length -eq 0 -and (Get-Date) -lt $deadline) {
  Start-Sleep -Seconds 1
  $info = Get-Item -LiteralPath $target
}
"portable: {0} ({1:N1} MB)" -f $target, ($info.Length / 1MB)
