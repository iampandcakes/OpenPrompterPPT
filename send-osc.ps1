# Sends one OSC message to the teleprompter, for testing without Companion.
#
# Examples (run from the project folder):
#   powershell -ExecutionPolicy Bypass -File send-osc.ps1 /prompter/toggle
#   powershell -ExecutionPolicy Bypass -File send-osc.ps1 /prompter/speed 8
#   powershell -ExecutionPolicy Bypass -File send-osc.ps1 /prompter/toggle -Target 192.168.1.20

param(
    [Parameter(Mandatory = $true)][string]$Address,
    [int]$Value,
    [string]$Target = "127.0.0.1",
    [int]$Port = 9000
)

# OSC text is ASCII, ends with at least one zero byte, and is padded
# with zeros so its length is a multiple of 4.
function ConvertTo-OscString([string]$text) {
    $bytes = [System.Text.Encoding]::ASCII.GetBytes($text)
    $pad = 4 - ($bytes.Length % 4)
    return [byte[]]($bytes + [byte[]]::new($pad))
}

$packet = ConvertTo-OscString $Address

if ($PSBoundParameters.ContainsKey("Value")) {
    # Type tag ",i" means one integer follows (big-endian, 4 bytes).
    $packet = $packet + (ConvertTo-OscString ",i")
    $number = [System.BitConverter]::GetBytes([int]$Value)
    [array]::Reverse($number)
    $packet = $packet + $number
} else {
    # Type tag "," means no arguments.
    $packet = $packet + (ConvertTo-OscString ",")
}

$client = New-Object System.Net.Sockets.UdpClient
[void]$client.Send([byte[]]$packet, $packet.Length, $Target, $Port)
$client.Close()

Write-Host "Sent $Address to ${Target}:$Port"
