# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# Offline handoff check: pwsh -File ./check-wav.ps1 -Path ./export.wav
# Checks RIFF structure and frame alignment, never decodes audio or opens a set.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Path)

function Get-WavState([System.IO.BinaryReader]$Reader) {
    $stream = $Reader.BaseStream
    if ($stream.Length -lt 12 -or $Reader.ReadUInt32() -ne 0x46464952) { return 'malformed' } # RIFF
    if ([long]$Reader.ReadUInt32() + 8 -ne $stream.Length) { return 'malformed' }
    if ($Reader.ReadUInt32() -ne 0x45564157) { return 'malformed' } # WAVE

    $alignment = 0
    $dataSeen = $false
    $chunks = 0
    while ($stream.Position -lt $stream.Length) {
        if (++$chunks -gt 4096) { return 'unsupported' }
        if ($stream.Length - $stream.Position -lt 8) { return 'malformed' }
        $id = $Reader.ReadUInt32()
        $size = [long]$Reader.ReadUInt32()
        $next = $stream.Position + $size + ($size % 2)
        if ($next -gt $stream.Length) { return 'malformed' }
        if ($id -eq 0x20746d66) { # fmt
            if ($alignment -or $size -lt 16) { return 'malformed' }
            $format = $Reader.ReadUInt16()
            $channels = $Reader.ReadUInt16()
            $rate = $Reader.ReadUInt32()
            $bytesPerSecond = $Reader.ReadUInt32()
            $alignment = $Reader.ReadUInt16()
            $bits = $Reader.ReadUInt16()
            # The optional extension length excludes the RIFF pad byte.
            if ($size -gt 16 -and ($size -lt 18 -or $Reader.ReadUInt16() -ne ($size - 18))) {
                return 'malformed'
            }
            if (!$channels -or !$rate -or !$bits -or !$alignment) { return 'malformed' }
            if ($format -notin 1,3) { return 'unsupported' }
            if (($format -eq 1 -and $bits -notin 8,16,24,32) -or
                ($format -eq 3 -and $bits -notin 32,64)) { return 'unsupported' }
            if ($channels * $bits -ne $alignment * 8 -or
                [long]$rate * $alignment -ne $bytesPerSecond) { return 'malformed' }
        } elseif ($id -eq 0x61746164) { # data
            if (!$alignment -or $dataSeen -or !$size -or $size % $alignment) { return 'malformed' }
            $dataSeen = $true
        }
        $stream.Position = $next
    }
    if (!$dataSeen) { return 'malformed' }
    return 'header_ok'
}

function Test-WavHandoff([string]$FilePath) {
    try {
        $file = Get-Item -LiteralPath $FilePath -ErrorAction Stop
        if ($file -isnot [System.IO.FileInfo]) { return 'unreadable' }
        $reader = [System.IO.BinaryReader]::new($file.OpenRead())
        try { Get-WavState $reader } finally { $reader.Dispose() }
    } catch [System.Management.Automation.ItemNotFoundException] {
        'missing'
    } catch {
        'unreadable'
    }
}

if ($MyInvocation.InvocationName -ne '.') {
    $state = Test-WavHandoff $Path
    [pscustomobject]@{ wavHeader = $state; pressureOneControlSupported = $false } | ConvertTo-Json -Compress
    if ($state -ne 'header_ok') { exit 1 }
    exit 0
}
