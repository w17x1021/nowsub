param(
    [string]$Config = "$PSScriptRoot\..\ocr-region.json",
    [string]$Region = "",
    [string]$Lang = "",
    [switch]$Watch,
    [int]$IntervalMs = 700,
    [string]$Save = ""
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Runtime.WindowsRuntime

if ($Region) {
    $p = $Region.Split(",")
    $rx = [int]$p[0]; $ry = [int]$p[1]; $rw = [int]$p[2]; $rh = [int]$p[3]
} elseif (Test-Path $Config) {
    $j = Get-Content $Config -Raw | ConvertFrom-Json
    $rx = [int]$j.x; $ry = [int]$j.y; $rw = [int]$j.w; $rh = [int]$j.h
    if (-not $Lang) { $Lang = [string]$j.lang }
} else {
    Write-Output "NO_REGION"; exit 2
}
if (-not $Lang) { $Lang = "ja" }
if (($rw -le 0) -or ($rh -le 0)) { Write-Output "NO_REGION"; exit 2 }

$asTaskMethod = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq "AsTask" -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq "IAsyncOperation``1"
})[0]

function Await($op, $type) {
    $task = $asTaskMethod.MakeGenericMethod($type).Invoke($null, @($op))
    $task.Wait(15000) | Out-Null
    return $task.Result
}

$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Storage.StorageFile, Windows.Foundation, ContentType = WindowsRuntime]

$script:ocrEngine = $null
function Get-OcrEngine([string]$code) {
    if ($null -ne $script:ocrEngine) { return $script:ocrEngine }
    $engine = $null
    if ($code) {
        try {
            $language = New-Object Windows.Globalization.Language $code
            $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($language)
        } catch { $engine = $null }
    }
    if ($null -eq $engine) { $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }
    $script:ocrEngine = $engine
    return $engine
}

function Read-ScreenText() {
    $srcbmp = New-Object System.Drawing.Bitmap $rw, $rh
    $g = [System.Drawing.Graphics]::FromImage($srcbmp)
    $g.CopyFromScreen($rx, $ry, 0, 0, $srcbmp.Size)
    $g.Dispose()
    # 2x upscale for better OCR accuracy
    $bmp = New-Object System.Drawing.Bitmap ($rw * 2), ($rh * 2)
    $g3 = [System.Drawing.Graphics]::FromImage($bmp)
    $g3.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g3.DrawImage($srcbmp, 0, 0, $bmp.Width, $bmp.Height)
    $g3.Dispose()
    $srcbmp.Dispose()
    $tmp = [System.IO.Path]::Combine($env:TEMP, "nowsub-ocr-read.png")
    $bmp.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    if ($Save) { Copy-Item $tmp $Save -Force }

    $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($tmp)) ([Windows.Storage.StorageFile])
    $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
    $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
    $engine = Get-OcrEngine $Lang
    if ($null -eq $engine) { $stream.Dispose(); return @() }
    $result = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
    $lines = @()
    foreach ($line in $result.Lines) {
        $t = $line.Text.Trim()
        if ($t) { $lines += $t }
    }
    $stream.Dispose()
    return $lines
}

if ($Watch) {
    Write-Output ("WATCH_START x={0} y={1} w={2} h={3} lang={4}" -f $rx, $ry, $rw, $rh, $Lang)
    $last = ""
    while ($true) {
        try {
            $lines = Read-ScreenText
            $text = ($lines -join " ")
            if ($text -and ($text -ne $last)) {
                $last = $text
                $stamp = Get-Date -Format "HH:mm:ss"
                Write-Output ("[{0}] {1}" -f $stamp, $text)
            }
        } catch {
            Write-Output ("[ERR] " + $_.Exception.Message)
        }
        Start-Sleep -Milliseconds $IntervalMs
    }
}

$out = Read-ScreenText
Write-Output ($out -join [Environment]::NewLine)