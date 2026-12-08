param([string]$Port = "45261", [int]$Seconds = 6)
$ErrorActionPreference = "Stop"
# ClientWebSocket is in System.dll

$ws = New-Object System.Net.WebSockets.ClientWebSocket
$uri = [Uri]("ws://127.0.0.1:$Port/v1/captions")
$ct = [System.Threading.CancellationToken]::None
$ws.ConnectAsync($uri, $ct).Wait(5000) | Out-Null
Write-Output "CONNECTED state=$($ws.State)"

$msg = '{"type":"get_inputs"}'
$bytes = [System.Text.Encoding]::UTF8.GetBytes($msg)
$seg = New-Object System.ArraySegment[byte] -ArgumentList @(,$bytes)
$ws.SendAsync($seg, [System.Net.WebSockets.WebSocketMessageType]::Text, $true, $ct).Wait(3000) | Out-Null
Write-Output "SENT get_inputs"

$buffer = New-Object byte[] 65536
$seg2 = New-Object System.ArraySegment[byte] -ArgumentList @(,$buffer)
$deadline = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $deadline -and $ws.State -eq "Open") {
    $task = $ws.ReceiveAsync($seg2, $ct)
    if (-not $task.Wait(1200)) { continue }
    $result = $task.Result
    if ($result.Count -gt 0) {
        $text = [System.Text.Encoding]::UTF8.GetString($buffer, 0, $result.Count)
        if ($text.Length -gt 220) { $text = $text.Substring(0, 220) + "..." }
        Write-Output ("<- " + $text)
    }
    if ($result.MessageType -eq [System.Net.WebSockets.WebSocketMessageType]::Close) {
        Write-Output "SERVER CLOSED"
        break
    }
}
Write-Output "FINAL state=$($ws.State)"
try { $ws.Dispose() } catch { }
