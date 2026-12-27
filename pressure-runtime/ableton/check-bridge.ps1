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
    [pscustomobject]@{
        state = $state
        exitCode = $code
        port = $TargetPort
        liveProcesses = $live.Count
        mcpProcesses = $clients.Count
        listeners = $bindings.Count
    }
}

if ($MyInvocation.InvocationName -ne '.') {
    try {
        $processes = @(Get-Process -ErrorAction Stop)
        $listeners = @(Get-NetTCPConnection -State Listen -ErrorAction Stop)
        $result = Get-BridgeSnapshot $processes $listeners $Port
    } catch {
        $result = [pscustomobject]@{ state = 'inspection_failed'; exitCode = 5; port = $Port }
    }
    $result | ConvertTo-Json -Compress
    exit $result.exitCode
}
