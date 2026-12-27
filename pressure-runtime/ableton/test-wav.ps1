# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/check-wav.ps1" -Path unused

# One synthetic silent mono PCM frame. No session, network or media library.
[byte[]]$pcm = 82,73,70,70,38,0,0,0,87,65,86,69,102,109,116,32,
    16,0,0,0,1,0,1,0,64,31,0,0,128,62,0,0,2,0,16,0,
    100,97,116,97,2,0,0,0,0,0
$temp = New-TemporaryFile
function Assert-Wav([byte[]]$bytes, $expected) {
    [IO.File]::WriteAllBytes($temp.FullName, $bytes)
    $actual = Test-WavHandoff $temp.FullName
    if ($actual -ne $expected) { throw "Expected $expected, got $actual" }
    if ([Convert]::ToBase64String([IO.File]::ReadAllBytes($temp.FullName)) -ne
        [Convert]::ToBase64String($bytes)) { throw 'Asset changed' }
}
try {
    Assert-Wav $pcm header_ok
    Assert-Wav @() malformed
    Assert-Wav $pcm[0..44] malformed
    foreach ($offset in 0,8,32,36,40) {
        $bad = $pcm.Clone()
        $bad[$offset] = 255
        Assert-Wav $bad malformed
    }
    $bad = $pcm.Clone()
    $bad[20] = 17
    Assert-Wav $bad unsupported
    $bad = $pcm.Clone()
    $bad[40] = 1
    Assert-Wav $bad malformed
} finally {
    Remove-Item -LiteralPath $temp.FullName
}
if ((Test-WavHandoff $temp.FullName) -ne 'missing') { throw 'Missing file accepted' }
'11 offline WAV checks passed'
