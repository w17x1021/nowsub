param(
    [switch]$Pick,
    [switch]$Watch,
    [string]$Region = "",
    [string]$Lang = "",
    [int]$IntervalMs = 700,
    [string]$Config = "$PSScriptRoot\..\dist\runtime\ocr-region.json",
    [string]$Save = ""
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Runtime.WindowsRuntime

function Get-Region {
    if ($Region) {
        $p = $Region.Split(',')
        return [pscustomobject]@{ x = [int]$p[0]; y = [int]$p[1]; w = [int]$p[2]; h = [int]$p[3]; lang = $Lang }
    }
    if (Test-Path $Config) {
        $j = Get-Content $Config -Raw | ConvertFrom-Json
        return [pscustomobject]@{ x = [int]$j.x; y = [int]$j.y; w = [int]$j.w; h = [int]$j.h; lang = [string]$j.lang }
    }
    return $null
}

# ---------------- 框选 ----------------
if ($Pick) {
    $screen = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $form = New-Object System.Windows.Forms.Form
    $form.FormBorderStyle = [System.Windows.Forms.FormBorderStyle]::None
    $form.StartPosition = [System.Windows.Forms.FormStartPosition]::Manual
    $form.Bounds = $screen
    $form.TopMost = $true
    $form.BackColor = [System.Drawing.Color]::Black
    $form.Opacity = 0.4
    $form.Cursor = [System.Windows.Forms.Cursors]::Cross
    $form.ShowInTaskbar = $false
    $form.KeyPreview = $true

    $lbl = New-Object System.Windows.Forms.Label
    $lbl.AutoSize = $true
    $lbl.ForeColor = [System.Drawing.Color]::Cyan
    $lbl.BackColor = [System.Drawing.Color]::Black
    $lbl.Font = New-Object System.Drawing.Font 'Microsoft YaHei', 14
    $lbl.Text = '拖拽框选字幕区域（Esc 取消）'
    $lbl.Location = New-Object System.Drawing.Point 40, 40
    $form.Controls.Add($lbl)

    $global:ocrStart = $null
    $global:ocrEnd = $null

    $form.Add_MouseDown({
        param($sender, $e)
        $global:ocrStart = $e.Location
        $global:ocrEnd = $null
    })
    $form.Add_MouseMove({
        param($sender, $e)
        if ($null -ne $global:ocrStart -and $e.Button -eq [System.Windows.Forms.MouseButtons]::Left) {
            $global:ocrEnd = $e.Location
            $sender.Invalidate()
        }
    })
    $form.Add_MouseUp({
        param($sender, $e)
        if ($null -ne $global:ocrStart) {
            $global:ocrEnd = $e.Location
            $sender.Close()
        }
    })
    $form.Add_Paint({
        param($sender, $e)
        if ($null -ne $global:ocrStart -and $null -ne $global:ocrEnd) {
            $left = [Math]::Min($global:ocrStart.X, $global:ocrEnd.X)
            $top = [Math]::Min($global:ocrStart.Y, $global:ocrEnd.Y)
            $width = [Math]::Abs($global:ocrStart.X - $global:ocrEnd.X)
            $height = [Math]::Abs($global:ocrStart.Y - $global:ocrEnd.Y)
            $rect = New-Object System.Drawing.Rectangle $left, $top, $width, $height
            $brush = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(70, 0, 200, 255))
            $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::Cyan), 2
            $e.Graphics.FillRectangle($brush, $rect)
            $e.Graphics.DrawRectangle($pen, $rect)
        }
    })
    $form.Add_KeyDown({
        param($sender, $e)
        if ($e.KeyCode -eq [System.Windows.Forms.Keys]::Escape) { $sender.Close() }
    })

    [void]$form.ShowDialog()

    if ($null -ne $global:ocrStart -and $null -ne $global:ocrEnd) {
        $x = $screen.Left + [Math]::Min($global:ocrStart.X, $global:ocrEnd.X)
        $y = $screen.Top + [Math]::Min($global:ocrStart.Y, $global:ocrEnd.Y)
        $w = [Math]::Abs($global:ocrStart.X - $global:ocrEnd.X)
        $h = [Math]::Abs($global:ocrStart.Y - $global:ocrEnd.Y)
        if ($w -ge 20 -and $h -ge 12) {
            if (-not $Lang) { $Lang = 'ja' }
            $obj = [ordered]@{ x = $x; y = $y; w = $w; h = $h; lang = $Lang }
            $dir = Split-Path -Parent $Config
            if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
            $obj | ConvertTo-Json | Set-Content -Path $Config -Encoding UTF8
            Write-Output ("REGION_SAVED x={0} y={1} w={2} h={3} lang={4}" -f $x, $y, $w, $h, $Lang)
        } else {
            Write-Output 'TOO_SMALL'
        }
    } else {
        Write-Output 'CANCELLED'
    }
    exit 0
}

# ---------------- OCR 引擎 ----------------
$script:asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await($op, $type) {
    $task = $script:asTask.MakeGenericMethod($type).Invoke($null, @($op))
    $task.Wait(15000) | Out-Null
    return $task.Result
}

$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Storage.StorageFile, Windows.Foundation, ContentType = WindowsRuntime]

$script:engine = $null
function Get-Engine([string]$code) {
    if ($script:engine) { return $script:engine }
    $engine = $null
    if ($code) {
        try {
            $language = New-Object Windows.Globalization.Language $code
            $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($language)
        } catch {
            $engine = $null
        }
    }
    if (-not $engine) { $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }
    $script:engine = $engine
    return $script:engine
}

function Read-Text($region) {
    $bmp = New-Object System.Drawing.Bitmap $region.w, $region.h
    $graphics = [System.Drawing.Graphics]::FromImage($bmp)
    $graphics.CopyFromScreen($region.x, $region.y, 0, 0, $bmp.Size)
    $graphics.Dispose()
    $tmp = [System.IO.Path]::Combine($env:TEMP, "nowsub-ocr-read.png")
    $bmp.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()

    $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($tmp)) ([Windows.Storage.StorageFile])
    $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
    $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])

    $engine = Get-Engine $region.lang
    if (-not $engine) { return @() }
    $result = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
    $lines = @()
    foreach ($line in $result.Lines) {
        $text = $line.Text.Trim()
        if ($text) { $lines += $text }
    }
    $stream.Dispose()
    return $lines
}

$region = Get-Region
if (-not $region) { Write-Output 'NO_REGION'; exit 2 }
if (-not $region.lang) { $region.lang = 'ja' }

if ($Watch) {
    Write-Output ("WATCH_START x={0} y={1} w={2} h={3} lang={4}" -f $region.x, $region.y, $region.w, $region.h, $region.lang)
    $last = ''
    while ($true) {
        try {
            $lines = Read-Text $region
            $text = ($lines -join ' ')
            if ($text -and $text -ne $last) {
                $last = $text
                $stamp = Get-Date -Format 'HH:mm:ss'
                Write-Output ("[{0}] {1}" -f $stamp, $text)
            }
        } catch {
            Write-Output ("[ERR] " + $_.Exception.Message)
        }
        Start-Sleep -Milliseconds $IntervalMs
    }
}

# 单次读取
$lines = Read-Text $region
Write-Output ($lines -join [Environment]::NewLine)
if ($Save) {
    Copy-Item ([System.IO.Path]::Combine($env:TEMP, 'nowsub-ocr-read.png')) $Save -Force
}
