# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/check-bridge.ps1"

$live = [pscustomobject]@{ ProcessName = 'Ableton Live 12 Standard'; Id = 11 }
$client = [pscustomobject]@{ ProcessName = 'ableton-studio-mcp'; Id = 12 }
function New-TestBinding($address, $owner) {
    [pscustomobject]@{ LocalAddress = $address; OwningProcess = $owner; LocalPort = 9877 }
}
$v4 = New-TestBinding '127.0.0.1' 11
$v6 = New-TestBinding '::1' 11
$other = New-TestBinding '::1' 12
$wildcard = New-TestBinding '0.0.0.0' 11

function Assert-Snapshot($processes, $bindings, $expected, $code, $target = 9877) {
    $actual = Get-BridgeSnapshot $processes $bindings $target
    Assert-Report $actual $expected $code
}
function Assert-Report($actual, $expected, $code) {
    $actual = $actual | ConvertTo-Json -Compress | ConvertFrom-Json
    if ($actual.pressureOneControlSupported -isnot [bool] -or $actual.pressureOneControlSupported -or
        $actual.message -notlike 'Pressure One cannot control Ableton Live. ?*') {
        throw "Missing control limitation for $expected"
    }
    if ($actual.state -ne $expected -or $actual.exitCode -ne $code) {
        throw "Expected $expected ($code), received $actual"
    }
    if (($actual | ConvertTo-Json) -match 'Live 12 Standard|ableton-studio-mcp|OwningProcess|LocalAddress|private error') {
        throw 'Unexpected identifying fields'
    }
}
Assert-Snapshot @($client) @() live_absent 1
Assert-Snapshot @($live) @() no_listener 2
Assert-Snapshot @($live) @($v4) no_listener 2 9878
Assert-Snapshot @($live, $client) @($v4, $v6) candidate 0
Assert-Snapshot @($live) @($v6) candidate 0
Assert-Snapshot @() @($other) owner_mismatch 3
Assert-Snapshot @($live) @($v4, $other) owner_mismatch 3
Assert-Snapshot @($live) @($other, $wildcard) non_loopback 4
& {
    function Get-Process { throw 'private error' }
    $failure = Invoke-BridgeInspection 9877
    Assert-Report $failure inspection_failed 5
    if ($null -ne $failure.listeners) { throw 'Unknown listeners reported as measured' }
}
& {
    function Get-Process { $live }
    function Get-NetTCPConnection { $v4 }
    $result = Invoke-BridgeInspection 9877
    Assert-Report $result candidate 0
    if ($result.listeners -ne 1 -or $result.liveProcesses -ne 1 -or $result.mcpProcesses -ne 0) {
        throw 'Incorrect process or listener counts'
    }
}
'10 offline bridge checks passed'
