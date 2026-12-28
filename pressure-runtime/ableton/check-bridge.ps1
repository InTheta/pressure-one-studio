# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param([ValidateRange(1,65535)][int]$Port = 9877)

function Get-BridgeSnapshot {
    param([array]$Processes, [array]$Listeners, [int]$TargetPort)

    $live = @($Processes | Where-Object {
        $_.ProcessName -match '^Ableton Live [0-9]+ (Lite|Intro|Standard|Suite|Trial)( Beta)?$'
    })
    $clients = @($Processes | Where-Object ProcessName -EQ 'ableton-studio-mcp')
    $bindings = @($Listeners | Where-Object LocalPort -EQ $TargetPort)
    $state = 'candidate'
    $code = 0
    if ($bindings | Where-Object LocalAddress -NotIn @('127.0.0.1', '::1')) {
        $state = 'non_loopback'
        $code = 4
    } elseif ($bindings | Where-Object { $_.OwningProcess -notin $live.Id }) {
        $state = 'owner_mismatch'
        $code = 3
    } elseif (!$live.Count) {
        $state = 'live_absent'
        $code = 1
    } elseif (!$bindings.Count) {
        $state = 'no_listener'
        $code = 2
    }
    New-BridgeReport $state $code $TargetPort $live.Count $clients.Count $bindings.Count
}

function New-BridgeReport {
    param($State, $Code, $TargetPort, $LiveCount, $ClientCount, $ListenerCount)

    $detail = switch ($State) {
        'candidate' { 'A Live process appears to own the local listener. Verify the session separately with Ableton MCP.' }
        'live_absent' { 'No matching Live process was found.' }
        'no_listener' { 'Live is running. Check the bridge port and control surface selection.' }
        'owner_mismatch' { 'Listener ownership is uncertain. Check the port before connecting.' }
        'non_loopback' { 'A listener is bound outside the expected loopback addresses. Review its binding before connecting.' }
        'inspection_failed' { 'Windows inspection failed. Check NetTCPIP availability and permissions.' }
    }
    [pscustomobject]@{
        pressureOneControlSupported = $false
        message = "Pressure One cannot control Ableton Live. $detail"
        state = $state
        exitCode = $code
        port = $TargetPort
        liveProcesses = $LiveCount
        mcpProcesses = $ClientCount
        listeners = $ListenerCount
    }
}

function Invoke-BridgeInspection {
    param([int]$TargetPort)
    try {
        $processes = @(Get-Process -ErrorAction Stop)
        $listeners = @(Get-NetTCPConnection -State Listen -ErrorAction Stop)
        Get-BridgeSnapshot $processes $listeners $TargetPort
    } catch {
        New-BridgeReport 'inspection_failed' 5 $TargetPort $null $null $null
    }
}

if ($MyInvocation.InvocationName -ne '.') {
    $result = Invoke-BridgeInspection $Port
    $result | ConvertTo-Json -Compress
    exit $result.exitCode
}
