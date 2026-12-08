param(
    [string]$Config = "$PSScriptRoot\..\ocr-region.json",
    [int]$IntervalMs = 700,
    [int]$MaxLines = 3,
    [string]$Layout = "live",
    [string]$StatusFile = "$env:TEMP\nowsub-chat-status.json"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

switch ($Layout) {
    "duo"   { $winW = 860; $winH = 250; $MaxLines = 5 }
    "anime" { $winW = 900; $winH = 130; $MaxLines = 2 }
    default { $winW = 820; $winH = 170; $MaxLines = 3 }
}

$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = "None"
$form.StartPosition = "Manual"
$form.Bounds = New-Object System.Drawing.Rectangle 120, 90, $winW, $winH
$form.TopMost = $true
$form.ShowInTaskbar = $false
$form.BackColor = [System.Drawing.Color]::Magenta
$form.TransparencyKey = [System.Drawing.Color]::Magenta

$global:rows = @("waiting for danmaku")
$global:lastKey = ""
$global:drag = $false
$global:dragPoint = New-Object System.Drawing.Point 0, 0

$form.add_Paint({
    param($s, $e)
    $g = $e.Graphics
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit

    $rect = New-Object System.Drawing.Rectangle 8, 8, ($s.Width - 17), ($s.Height - 17)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 36
    $path.AddArc($rect.X, $rect.Y, $d, $d, 180, 90)
    $path.AddArc(($rect.Right - $d), $rect.Y, $d, $d, 270, 90)
    $path.AddArc(($rect.Right - $d), ($rect.Bottom - $d), $d, $d, 0, 90)
    $path.AddArc($rect.X, ($rect.Bottom - $d), $d, $d, 90, 90)
    $path.CloseFigure()
    $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::White), 2
    $pen.DashStyle = [System.Drawing.Drawing2D.DashStyle]::Dash
    $pen.DashPattern = @(4, 3)
    $g.DrawPath($pen, $path)

    $font = New-Object System.Drawing.Font "Microsoft YaHei", 15, ([System.Drawing.FontStyle]::Bold)
    $rows = @($global:rows)
    $lineHeight = 34
    $total = $rows.Count * $lineHeight
    $y = ($s.Height - $total) / 2
    $fmt = New-Object System.Drawing.StringFormat
    $fmt.Alignment = [System.Drawing.StringAlignment]::Center
    $fmt.LineAlignment = [System.Drawing.StringAlignment]::Center
    foreach ($row in $rows) {
        $r = New-Object System.Drawing.RectangleF 20, $y, ($s.Width - 40), $lineHeight
        $tp = New-Object System.Drawing.Drawing2D.GraphicsPath
        $tp.AddString([string]$row, $font.FontFamily, [int]$font.Style, $font.Size, $r, $fmt)
        $outline = New-Object System.Drawing.Pen ([System.Drawing.Color]::Black), 5
        $outline.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round
        $g.DrawPath($outline, $tp)
        $white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::White)
        $g.FillPath($white, $tp)
        $tp.Dispose(); $outline.Dispose(); $white.Dispose()
        $y += $lineHeight
    }
    $font.Dispose(); $pen.Dispose(); $path.Dispose()
})

$form.add_MouseDown({ param($s, $e) $global:drag = $true; $global:dragPoint = $e.Location })
$form.add_MouseMove({ param($s, $e) if ($global:drag) { $s.Left += ($e.X - $global:dragPoint.X); $s.Top += ($e.Y - $global:dragPoint.Y) } })
$form.add_MouseUp({ param($s, $e) $global:drag = $false })

# 只读状态文件：极简、无阻塞、无 WinRT
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = $IntervalMs
$timer.add_Tick({
    try {
        if (Test-Path $StatusFile) {
            $raw = Get-Content $StatusFile -Raw -Encoding UTF8 -ErrorAction Stop
            if ($raw) {
                $obj = $raw | ConvertFrom-Json -ErrorAction Stop
                $rows = @()
                if ($obj.original) { $rows += [string]$obj.original }
                if ($obj.translated) { $rows += [string]$obj.translated }
                if ($rows.Count -gt 0) {
                    $key = ($rows -join "|")
                    if ($key -ne $global:lastKey) {
                        $global:lastKey = $key
                        $global:rows = $rows
                        $form.Invalidate()
                    }
                }
            }
        }
    } catch { }
})

$global:workerProc = $null

function Stop-Workers {
    if ($global:workerProc -and -not $global:workerProc.HasExited) {
        try { $global:workerProc.Kill() } catch { }
    }
    $global:workerProc = $null
    # 兜底：清掉遗留的 worker 进程
    Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.CommandLine -and $_.CommandLine -like "*ocr-worker.ps1*" -and $_.ProcessId -ne $PID
    } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}

$form.add_Shown({
    $timer.Start()
    Stop-Workers
    try {
        $global:workerProc = Start-Process powershell -ArgumentList @(
            "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot "ocr-worker.ps1"),
            "-Config", $Config, "-MaxLines", $MaxLines, "-StatusFile", $StatusFile
        ) -WindowStyle Hidden -PassThru
    } catch { }
})

$form.add_FormClosing({
    $timer.Stop()
    Stop-Workers
})

[void]$form.ShowDialog()
