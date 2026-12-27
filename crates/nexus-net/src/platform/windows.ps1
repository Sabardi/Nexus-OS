# Read-only network facts for NEXUS OS. Reads with Get-* cmdlets, the
# registry and `query session`; changes nothing on the computer. Output is one JSON object.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

# Windows PowerShell 5.1 otherwise writes some arrays as { value, Count }. This
# affects only this process.
Remove-TypeData -TypeName System.Array -ErrorAction SilentlyContinue

function Read-Fact([scriptblock]$query) {
    try { @{ ok = $true; value = (& $query) } }
    catch { @{ ok = $false; error = $_.Exception.Message } }
}

$rdpKey = 'HKLM:\System\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp'
$listening = Read-Fact { , @(Get-NetTCPConnection -State Listen | ForEach-Object { [int]$_.LocalPort }) }

$facts = @{
    gateways       = Read-Fact { , @(Get-NetRoute -DestinationPrefix '0.0.0.0/0' | ForEach-Object { "$($_.NextHop) ($($_.InterfaceAlias))" }) }
    routes         = Read-Fact { , @(Get-NetRoute -AddressFamily IPv4 | ForEach-Object { "$($_.DestinationPrefix) via $($_.NextHop) dev $($_.InterfaceAlias)" }) }
    dns            = Read-Fact { , @(Get-DnsClientServerAddress -AddressFamily IPv4 | Where-Object { $_.ServerAddresses } | ForEach-Object { "$($_.ServerAddresses -join ' ') ($($_.InterfaceAlias))" }) }
    rdp_firewall   = Read-Fact { , @(Get-NetFirewallRule -Group '@FirewallAPI.dll,-28752' | ForEach-Object { "$($_.Name): enabled=$($_.Enabled) action=$($_.Action)" }) }
    remote_desktop = Read-Fact {
        $port = [int](Get-ItemProperty -Path $rdpKey -Name PortNumber).PortNumber
        $sessions = @()
        if (Get-Command query.exe -ErrorAction SilentlyContinue) {
            $sessions = @(query.exe session 2>$null | Select-Object -Skip 1 | ForEach-Object { "$_".Trim() } | Where-Object { $_ })
        }
        if (-not $listening.ok) { throw $listening.error }
        @{ port = $port; listening = ($listening.value -contains $port); sessions = $sessions }
    }
    connections    = Read-Fact {
        if (-not $listening.ok) { throw $listening.error }
        $established = @(Get-NetTCPConnection -State Established -ErrorAction SilentlyContinue).Count
        @{ established = $established; listening = $listening.value.Count }
    }
}
$facts | ConvertTo-Json -Depth 5 -Compress
