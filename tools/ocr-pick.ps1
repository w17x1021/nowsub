param([string]$Config = "$PSScriptRoot\..\ocr-region.json", [string]$Lang = "ja")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$screen = [System.Windows.Forms.SystemInformation]::VirtualScreen
$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = "None"
$form.StartPosition = "Manual"
$form.Bounds = $screen
$form.TopMost = $true
$form.BackColor = [System.Drawing.Color]::Black
$form.Opacity = 0.4
$form.Cursor = [System.Windows.Forms.Cursors]::Cross
$form.ShowInTaskbar = $false
$form.KeyPreview = $true

$script:startPt = $null
$script:endPt = $null

$form.add_MouseDown({ param($s, $e) $script:startPt = $e.Location; $script:endPt = $null })
$form.add_MouseMove({
    param($s, $e)
    if (($null -ne $script:startPt) -and ($e.Button -eq [System.Windows.Forms.MouseButtons]::Left)) {
        $script:endPt = $e.Location
        $s.Invalidate()
    }
})
$form.add_MouseUp({
    param($s, $e)
    if ($null -ne $script:startPt) { $script:endPt = $e.Location; $s.Close() }
})
$form.add_Paint({
    param($s, $e)
    if (($null -ne $script:startPt) -and ($null -ne $script:endPt)) {
        $l = [Math]::Min($script:startPt.X, $script:endPt.X)
        $t = [Math]::Min($script:startPt.Y, $script:endPt.Y)
        $w = [Math]::Abs($script:startPt.X - $script:endPt.X)
        $h = [Math]::Abs($script:startPt.Y - $script:endPt.Y)
        $r = New-Object System.Drawing.Rectangle $l, $t, $w, $h
        $b = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(70, 0, 200, 255))
        $p = New-Object System.Drawing.Pen ([System.Drawing.Color]::Cyan), 2
        $e.Graphics.FillRectangle($b, $r)
        $e.Graphics.DrawRectangle($p, $r)
    }
})
$form.add_KeyDown({ param($s, $e) if ($e.KeyCode -eq [System.Windows.Forms.Keys]::Escape) { $s.Close() } })

[void]$form.ShowDialog()

if (($null -eq $script:startPt) -or ($null -eq $script:endPt)) { Write-Output "CANCELLED"; exit 0 }
$x = $screen.Left + [Math]::Min($script:startPt.X, $script:endPt.X)
$y = $screen.Top + [Math]::Min($script:startPt.Y, $script:endPt.Y)
$w = [Math]::Abs($script:startPt.X - $script:endPt.X)
$h = [Math]::Abs($script:startPt.Y - $script:endPt.Y)
if (($w -lt 20) -or ($h -lt 12)) { Write-Output "TOO_SMALL"; exit 0 }

$dir = Split-Path -Parent $Config
if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$data = [ordered]@{ x = $x; y = $y; w = $w; h = $h; lang = $Lang }
$data | ConvertTo-Json | Set-Content -Path $Config -Encoding UTF8
Write-Output ("REGION_SAVED x={0} y={1} w={2} h={3} lang={4}" -f $x, $y, $w, $h, $Lang)