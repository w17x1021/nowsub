param(
    [string]$Config = "$PSScriptRoot\..\ocr-region.json",
    [string]$Lang = "",
    [int]$IntervalMs = 700,
    [int]$MaxLines = 3,
    [string]$StatusFile = "$env:TEMP\nowsub-chat-status.json"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Runtime.WindowsRuntime

if (-not (Test-Path $Config)) { Write-Output "NO_REGION"; exit 2 }
$j = Get-Content $Config -Raw | ConvertFrom-Json
$rx = [int]$j.x; $ry = [int]$j.y; $rw = [int]$j.w; $rh = [int]$j.h
if (-not $Lang) { $Lang = [string]$j.lang }
if (-not $Lang -or $Lang -eq "auto") { $Lang = "" }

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

$engine = $null
if ($Lang) {
    try { $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage((New-Object Windows.Globalization.Language $Lang)) } catch { }
}
if (-not $engine) { $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }
if (-not $engine) { Write-Output "NO_ENGINE"; exit 3 }

function Detect-Lang([string]$text) {
    if ($text -match "[\u3040-\u30FF]") { return "ja" }
    if ($text -match "[\u4E00-\u9FFF]") { return "zh" }
    return "en"
}
function Translate-Text([string]$text) {
    if (-not $text) { return "" }
    $src = Detect-Lang $text
    if ($src -eq "zh") { return "" }
    try {
        $q = [System.Uri]::EscapeDataString($text)
        $pair = [System.Uri]::EscapeDataString("$src|zh-CN")
        $r = Invoke-RestMethod -Uri "https://api.mymemory.translated.net/get?q=$q&langpair=$pair" -TimeoutSec 8
        $out = [string]$r.responseData.translatedText
        if ($out -and ($out -notmatch "^MYMEMORY WARNING")) { return $out }
    } catch { }
    return ""
}

Write-Output ("WORKER_START x={0} y={1} w={2} h={3} lang={4}" -f $rx, $ry, $rw, $rh, $Lang)
$last = ""
while ($true) {
    try {
        $src = New-Object System.Drawing.Bitmap $rw, $rh
        $g2 = [System.Drawing.Graphics]::FromImage($src)
        $g2.CopyFromScreen($rx, $ry, 0, 0, $src.Size)
        $g2.Dispose()
        # 2x upscale for better OCR accuracy on small subtitles
        $img = New-Object System.Drawing.Bitmap ($rw * 2), ($rh * 2)
        $g3 = [System.Drawing.Graphics]::FromImage($img)
        $g3.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g3.DrawImage($src, 0, 0, $img.Width, $img.Height)
        $g3.Dispose()
        $src.Dispose()
        $tmp = [System.IO.Path]::Combine($env:TEMP, "nowsub-chat-ocr.png")
        $img.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
        $img.Dispose()

        $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($tmp)) ([Windows.Storage.StorageFile])
        $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
        $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
        $sb = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
        $res = Await ($engine.RecognizeAsync($sb)) ([Windows.Media.Ocr.OcrResult])
        $lines = @()
        foreach ($line in $res.Lines) {
            $t = $line.Text.Trim()
            if (-not $t) { continue }
            if ($lines -notcontains $t) { $lines += $t }
        }
        $stream.Dispose()
        if ($lines.Count -gt $MaxLines) { $lines = $lines[($lines.Count - $MaxLines)..($lines.Count - 1)] }
        $original = ($lines -join "  ")
        if ($original.Length -gt 56) { $original = $original.Substring(0, 56) + "..." }
        if ($original -and ($original -ne $last)) {
            $last = $original
            $translated = Translate-Text $original
            $payload = [ordered]@{ original = $original; translated = $translated; ts = (Get-Date -Format "HH:mm:ss") }
            $payload | ConvertTo-Json -Compress | Set-Content -Path $StatusFile -Encoding UTF8
            Write-Output ("[{0}] {1}" -f $payload.ts, $original)
        }
    } catch { }
    Start-Sleep -Milliseconds $IntervalMs
}
