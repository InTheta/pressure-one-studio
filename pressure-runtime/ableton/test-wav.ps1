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
    # A 16-byte format can be followed by a two-byte extension length.
    # A pad byte cannot supply a missing byte of that length.
    [byte[]]$extended = $pcm[0..35] + @(0,0) + $pcm[36..45]
    $extended[4] = 40
    $extended[16] = 18
    Assert-Wav $extended header_ok
    $extended[16] = 17
    Assert-Wav $extended malformed
    $extended[16] = 18
    $extended[36] = 2
    Assert-Wav $extended malformed

    # Odd-sized metadata is valid with padding. A second data chunk is not.
    [byte[]]$metadata = $pcm[0..35] + @(74,85,78,75,1,0,0,0,7,0) + $pcm[36..45]
    $metadata[4] = 48
    Assert-Wav $metadata header_ok
    [byte[]]$duplicate = $pcm + $pcm[36..45]
    $duplicate[4] = 48
    Assert-Wav $duplicate malformed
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
'16 offline WAV checks passed'
