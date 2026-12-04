# Genera l'icona di MoliCompressor: martello che colpisce la pila di server
# con la testa, manico verso l'alto. Produce icon.png (1024) e un ICO
# multi-risoluzione (16 → 256) in src-tauri/icons/.
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$outPng = Join-Path $root 'src-tauri\icons\icon.png'
$outUiPng = Join-Path $root 'ui\icon.png'
$outIco = Join-Path $root 'src-tauri\icons\icon.ico'

$size = 1024
$bmp = New-Object System.Drawing.Bitmap($size, $size)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.Clear([System.Drawing.Color]::Black)

$blue = [System.Drawing.Color]::FromArgb(30, 99, 230)
$blueTop = [System.Drawing.Color]::FromArgb(58, 134, 255)
$blueSide = [System.Drawing.Color]::FromArgb(20, 72, 168)
$blueHi = [System.Drawing.Color]::FromArgb(92, 158, 255)
$ink = [System.Drawing.Color]::FromArgb(5, 8, 15)

# --- alone blu ---
$glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$glowPath.AddEllipse(120, 150, 790, 760)
$glow = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
$glow.CenterColor = [System.Drawing.Color]::FromArgb(85, 47, 123, 255)
$glow.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 47, 123, 255))
$g.FillPath($glow, $glowPath)

$inkPen = New-Object System.Drawing.Pen($ink, 12)
$inkPen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round
$blueBrush = New-Object System.Drawing.SolidBrush($blue)
$topBrush = New-Object System.Drawing.SolidBrush($blueTop)
$sideBrush = New-Object System.Drawing.SolidBrush($blueSide)
$hiBrush = New-Object System.Drawing.SolidBrush($blueHi)

# --- pila di server (3 lastre in prospettiva) ---
function Add-Slab([int]$x, [int]$y, [int]$w, [int]$h) {
  $depth = 46
  $front = New-Object System.Drawing.Drawing2D.GraphicsPath
  $front.AddRectangle((New-Object System.Drawing.Rectangle($x, $y, $w, $h)))
  $g.FillPath($blueBrush, $front)
  $g.DrawPath($inkPen, $front)

  $top = New-Object System.Drawing.Drawing2D.GraphicsPath
  $top.AddPolygon(@(
    (New-Object System.Drawing.Point($x, $y)),
    (New-Object System.Drawing.Point(($x + $depth), ($y - $depth))),
    (New-Object System.Drawing.Point(($x + $w + $depth), ($y - $depth))),
    (New-Object System.Drawing.Point(($x + $w), $y))
  ))
  $g.FillPath($topBrush, $top)
  $g.DrawPath($inkPen, $top)

  $side = New-Object System.Drawing.Drawing2D.GraphicsPath
  $side.AddPolygon(@(
    (New-Object System.Drawing.Point(($x + $w), $y)),
    (New-Object System.Drawing.Point(($x + $w + $depth), ($y - $depth))),
    (New-Object System.Drawing.Point(($x + $w + $depth), ($y + $h - $depth))),
    (New-Object System.Drawing.Point(($x + $w), ($y + $h)))
  ))
  $g.FillPath($sideBrush, $side)
  $g.DrawPath($inkPen, $side)

  # feritoie e LED sulla facciata
  $slot = New-Object System.Drawing.SolidBrush($ink)
  $g.FillRectangle($slot, ($x + 34), ($y + 24), 150, 14)
  $g.FillRectangle($slot, ($x + 34), ($y + 52), 88, 12)
  $g.FillRectangle($slot, ($x + $w - 54), ($y + 26), 22, 22)
  $slot.Dispose()

  # bordo luminoso superiore
  $line = New-Object System.Drawing.Pen($blueHi, 6)
  $g.DrawLine($line, ($x + 8), ($y + 4), ($x + $w - 8), ($y + 4))
  $line.Dispose()
}

Add-Slab 300 556 360 84
Add-Slab 300 664 360 84
Add-Slab 300 772 360 84

# --- martello ---
$handleStart = New-Object System.Drawing.PointF(300, 236)
$handleEnd = New-Object System.Drawing.PointF(606, 452)
$headCenter = New-Object System.Drawing.PointF(612, 452)
$angle = -52.0
$headLength = 244.0
$headThick = 124.0

# manico: contorno scuro, corpo blu, riflesso
$outline = New-Object System.Drawing.Pen($ink, 104)
$outline.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
$outline.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
$g.DrawLine($outline, $handleStart, $handleEnd)

$body = New-Object System.Drawing.Pen($blue, 76)
$body.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
$body.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
$g.DrawLine($body, $handleStart, $handleEnd)

$shine = New-Object System.Drawing.Pen($blueHi, 16)
$shine.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
$shine.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
$g.DrawLine($shine, (New-Object System.Drawing.PointF(322, 246)), (New-Object System.Drawing.PointF(596, 442)))

# testa: rettangolo ruotato, perpendicolare al manico
$state = $g.Save()
$g.TranslateTransform($headCenter.X, $headCenter.Y)
$g.RotateTransform($angle)
$halfLen = $headLength / 2
$halfThick = $headThick / 2
# Testa: rettangolo con la bocca a V sull'estremità lontana dal colpo.
$headPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$headPath.AddPolygon(@(
  (New-Object System.Drawing.PointF((-1 * $halfLen), (-1 * $halfThick))),
  (New-Object System.Drawing.PointF($halfLen, (-1 * $halfThick))),
  (New-Object System.Drawing.PointF(($halfLen - 40), 0)),
  (New-Object System.Drawing.PointF($halfLen, $halfThick)),
  (New-Object System.Drawing.PointF((-1 * $halfLen), $halfThick))
))
$g.FillPath($blueBrush, $headPath)
$g.DrawPath($inkPen, $headPath)

# faccia battente (estremità che colpisce) e riflesso
$face = [System.Drawing.RectangleF]::new(($halfLen * -1 + 6), ($halfThick * -1 + 8), 44, ($headThick - 16))
$facePath = New-Object System.Drawing.Drawing2D.GraphicsPath
$facePath.AddRectangle($face)
$faceBrush = New-Object System.Drawing.SolidBrush($blueTop)
$g.FillPath($faceBrush, $facePath)

$reflex = [System.Drawing.RectangleF]::new(-60, ($halfThick * -1 + 16), 150, 16)
$reflexPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$reflexPath.AddRectangle($reflex)
$g.FillPath($hiBrush, $reflexPath)
$g.Restore($state)

# --- scintille dell'impatto ---
$spark = New-Object System.Drawing.Pen($blueHi, 14)
$spark.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
$spark.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
$sparks = @(
  @(690, 520, 748, 556),
  @(706, 596, 772, 618),
  @(636, 596, 660, 660),
  @(690, 452, 760, 430),
  @(626, 640, 612, 700)
)
foreach ($s in $sparks) {
  $g.DrawLine($spark, (New-Object System.Drawing.PointF($s[0], $s[1])), (New-Object System.Drawing.PointF($s[2], $s[3])))
}

$g.Dispose()
$bmp.Save($outPng, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Save($outUiPng, [System.Drawing.Imaging.ImageFormat]::Png)

# --- ICO multi-risoluzione (voci BMP 32 bit) ---
function Get-BmpEntry([System.Drawing.Bitmap]$source, [int]$dim) {
  $scaled = New-Object System.Drawing.Bitmap($dim, $dim)
  $sg = [System.Drawing.Graphics]::FromImage($scaled)
  $sg.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $sg.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $sg.DrawImage($source, 0, 0, $dim, $dim)
  $sg.Dispose()

  $ms = New-Object System.IO.MemoryStream
  $bw = New-Object System.IO.BinaryWriter($ms)
  $bw.Write([int]40)
  $bw.Write([int]$dim)
  $bw.Write([int]($dim * 2))
  $bw.Write([int16]1)
  $bw.Write([int16]32)
  $bw.Write([int]0)
  $bw.Write([int]($dim * $dim * 4))
  $bw.Write([int]0)
  $bw.Write([int]0)
  $bw.Write([int]0)
  $bw.Write([int]0)
  for ($y = $dim - 1; $y -ge 0; $y--) {
    for ($x = 0; $x -lt $dim; $x++) {
      $c = $scaled.GetPixel($x, $y)
      $bw.Write([byte]$c.B)
      $bw.Write([byte]$c.G)
      $bw.Write([byte]$c.R)
      $bw.Write([byte]$c.A)
    }
  }
  $rowBytes = [int]([math]::Ceiling($dim / 32.0) * 4)
  $bw.Write((New-Object byte[] ($rowBytes * $dim)))
  $bw.Flush()
  $bytes = $ms.ToArray()
  $bw.Dispose()
  $ms.Dispose()
  $scaled.Dispose()
  return $bytes
}

$sizes = @(16, 24, 32, 48, 64, 128, 256)
$entries = @()
foreach ($dim in $sizes) {
  $entries += , @($dim, (Get-BmpEntry $bmp $dim))
}

$icoStream = New-Object System.IO.MemoryStream
$icoWriter = New-Object System.IO.BinaryWriter($icoStream)
$icoWriter.Write([int16]0)
$icoWriter.Write([int16]1)
$icoWriter.Write([int16]$entries.Count)
$offset = 6 + (16 * $entries.Count)
foreach ($entry in $entries) {
  $dim = $entry[0]
  $bytes = $entry[1]
  $icoWriter.Write([byte]$(if ($dim -ge 256) { 0 } else { $dim }))
  $icoWriter.Write([byte]$(if ($dim -ge 256) { 0 } else { $dim }))
  $icoWriter.Write([byte]0)
  $icoWriter.Write([byte]0)
  $icoWriter.Write([int16]1)
  $icoWriter.Write([int16]32)
  $icoWriter.Write([int]$bytes.Length)
  $icoWriter.Write([int]$offset)
  $offset += $bytes.Length
}
foreach ($entry in $entries) {
  $icoWriter.Write([byte[]]$entry[1])
}
$icoWriter.Flush()
[System.IO.File]::WriteAllBytes($outIco, $icoStream.ToArray())

$icoWriter.Dispose()
$icoStream.Dispose()
$bmp.Dispose()

Write-Host "icon.png + ui/icon.png + icon.ico ($($sizes -join ',')) written"
