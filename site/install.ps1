# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
Install Pressure One for the current Windows user. No administrator rights are needed.

.DESCRIPTION
The app goes in %LOCALAPPDATA%\Programs\Pressure One\app, where its own updater can replace it.
The version it replaces is kept for -Rollback. Projects, settings, keys and models live elsewhere
and are never touched.

The checksum comes from the same GitHub release as the download: it proves the file arrived whole
and unchanged, not who built it. The programs have no Windows signature. This script marks them as
downloaded, as a browser would, so SmartScreen makes its normal check the first time you open it.

.EXAMPLE
irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1 | iex

.EXAMPLE
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1))) -DryRun
#>
[CmdletBinding()]
param(
    # A version such as 0.1.0-beta.4. The default is the newest release.
    [string]$Version = '',
    # Install in this new or empty folder instead of the usual one.
    [string]$InstallDir = '',
    # A release archive you already have, and its SHA256SUMS (default: the one beside it).
    [string]$Archive = '',
    [string]$Checksums = '',
    # Open Pressure One when done.
    [switch]$Launch,
    # Say what would happen and change nothing.
    [switch]$DryRun,
    # Print only problems and the result.
    [switch]$Quiet,
    # Go back to the version installed before this one.
    [switch]$Rollback,
    # Remove the app, and leave projects and settings alone.
    [switch]$Uninstall,
    # With -Uninstall: remove or keep the agent connections that setup added.
    [ValidateSet('', 'remove', 'keep')][string]$Agents = '',
    # Only install the agent skill.
    [ValidateSet('', 'claude', 'codex', 'all')][string]$Skill = ''
)

# Everything runs in a child scope, so `irm | iex` leaves nothing behind in the person's session.
$outcome = & {
    param($Version, $InstallDir, $Archive, $Checksums, $Launch, $DryRun, $Quiet, $Rollback, $Uninstall, $Agents, $Skill)

    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $InformationPreference = 'Continue'
    Set-StrictMode -Version 2

    $repo = 'InTheta/pressure-one-studio'
    $api = "https://api.github.com/repos/$repo/releases?per_page=100"
    $files = "https://github.com/$repo/releases/download"
    $raw = "https://raw.githubusercontent.com/$repo/pressure/skills/pressure-one-setup"
    # For the tests only, and only on this computer.
    if ($env:PRESSURE_ONE_TEST_FEED -match '^http://127\.0\.0\.1:\d+$') {
        $api = "$env:PRESSURE_ONE_TEST_FEED/releases.json"
        $files = "$env:PRESSURE_ONE_TEST_FEED/download"
        $raw = "$env:PRESSURE_ONE_TEST_FEED/skill"
    }
    $asset = 'Pressure-One-Windows-x64.zip'
    $top = 'Pressure One/'
    $programs = 'Pressure.exe', 'pressure-runtime.exe', 'suhina-cli.exe', 'suhina-lua-runner.exe', 'suhina-plugin-host.exe'
    $utf8 = New-Object System.Text.UTF8Encoding $false

    function Say([string]$Text) { if (!$Quiet) { Write-Information $Text } }
    function Result([string]$Text) { Write-Information $Text }
    # Stops the run. Code 1 is a failure, code 2 needs the person first.
    function Stop-Install([string]$Text, [int]$Code = 1) {
        $problem = New-Object System.Exception $Text
        $problem.Data['PressureOne'] = $Code
        throw $problem
    }

    function Get-Web([string]$Url, [string]$OutFile) {
        for ($try = 1; ; $try++) {
            try {
                Invoke-WebRequest -Uri $Url -OutFile $OutFile -UseBasicParsing -TimeoutSec 120 -UserAgent 'pressure-one-installer'
                return
            } catch {
                if ($try -ge 3) { throw }
                Start-Sleep -Seconds $try
            }
        }
    }

    function Get-Sha([string]$Path) { (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() }
    function Get-FreeByte([string]$Path) { (New-Object System.IO.DriveInfo ([IO.Path]::GetPathRoot($Path))).AvailableFreeSpace }
    function Read-Json([string]$Path) {
        if (Test-Path -LiteralPath $Path) { [IO.File]::ReadAllText($Path) | ConvertFrom-Json } else { $null }
    }
    # Written beside and moved over, so a full disk cannot leave half a file.
    function Write-Json([string]$Path, $Value) {
        $text = ConvertTo-Json -InputObject $Value -Depth 5
        if ((Test-Path -LiteralPath $Path) -and [IO.File]::ReadAllText($Path) -eq $text) { return }
        [IO.File]::WriteAllText("$Path.new", $text, $utf8)
        Move-Item -LiteralPath "$Path.new" -Destination $Path -Force
    }
    function Move-Entry([string]$From, [string]$To) {
        if (Test-Path -LiteralPath $From -PathType Container) { [IO.Directory]::Move($From, $To) } else { [IO.File]::Move($From, $To) }
    }

    # A finished release is newer than its betas, and beta 10 is newer than beta 9.
    function Get-VersionKey([string]$Text) {
        if ($Text -notmatch '^(\d+)\.(\d+)\.(\d+)(?:-(beta|rc)\.(\d+))?$') { return $null }
        $stage = 3
        $last = 0
        $numbers = [int]$Matches[1], [int]$Matches[2], [int]$Matches[3]
        if ($Matches.ContainsKey(4)) {
            $stage = if ($Matches[4] -eq 'rc') { 2 } else { 1 }
            $last = [int]$Matches[5]
        }
        '{0:d6}{1:d6}{2:d6}{3}{4:d6}' -f $numbers[0], $numbers[1], $numbers[2], $stage, $last
    }

    # The newest release that has both the archive and its checksums, a finished one before any beta.
    function Find-Release($List) {
        $best = ''
        $found = $null
        foreach ($release in $List) {
            if ($release.draft -or $release.tag_name -notmatch '^pressure-one-v(.+)$') { continue }
            $name = $Matches[1]
            $key = Get-VersionKey $name
            $assets = @($release.assets | ForEach-Object { $_.name })
            if (!$key -or $assets -notcontains $asset -or $assets -notcontains 'SHA256SUMS') { continue }
            $key = $(if ($name.Contains('-')) { '0' } else { '1' }) + $key
            if ([string]::CompareOrdinal($key, $best) -gt 0) {
                $best = $key
                $found = [pscustomobject]@{
                    Version = $name
                    Size    = [long]($release.assets | Where-Object { $_.name -eq $asset } | Select-Object -First 1).size
                }
            }
        }
        $found
    }

    if (![Environment]::Is64BitOperatingSystem) { Stop-Install 'Pressure One for Windows needs 64-bit Windows.' }
    if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') {
        Say 'This computer has an Arm processor. The build is for x64 and has not been tested here.'
    }
    # Older Windows PowerShell does not offer TLS 1.2 by itself.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

    $root = if ($InstallDir) { $InstallDir } else { Join-Path $env:LOCALAPPDATA 'Programs\Pressure One' }
    $root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($root).TrimEnd('\')
    $app = Join-Path $root 'app'
    $currentFile = Join-Path $root 'current.json'
    $previousFile = Join-Path $root 'previous.json'
    $journalFile = Join-Path $root 'swap.json'
    $shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Pressure One.lnk'

    function Test-Editor {
        foreach ($process in @(Get-Process -Name Pressure -ErrorAction SilentlyContinue)) {
            $path = $process.Path
            if ($path) {
                if ($path -eq (Join-Path $app 'Pressure.exe')) { return $true }
                continue
            }
            # One that has just closed has no path. One running as administrator hides it: take it for ours.
            try { if ($process.HasExited) { continue } } catch { return $true }
            return $true
        }
        $false
    }
    function Assert-Closed {
        if (Test-Editor) { Stop-Install 'Pressure One is open. Save your work, close it and run this again. Nothing was changed.' 2 }
    }
    # Whether the five programs are the ones this script installed. The app's own updater changes them.
    function Test-Intact($Record, [string]$Folder = $app) {
        $names = @($Record.programs.PSObject.Properties.Name)
        if ($names.Count -ne $programs.Count) { return $false }
        foreach ($name in $programs) {
            $path = Join-Path $Folder $name
            if ($names -notcontains $name -or !(Test-Path -LiteralPath $path -PathType Leaf) -or (Get-Sha $path) -ne $Record.programs.$name) { return $false }
        }
        $true
    }

    # Links, junctions and other special folders. Asks about the item itself, never where it leads.
    function Test-Link([string]$Path) {
        try { [bool]([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) } catch { $false }
    }
    # The first link at or under a path, without going into any.
    function Find-Link([string]$Path) {
        $todo = New-Object System.Collections.Stack
        $todo.Push($Path)
        while ($todo.Count) {
            $one = $todo.Pop()
            if (Test-Link $one) { return $one }
            if ([IO.Directory]::Exists($one)) { foreach ($entry in [IO.Directory]::GetFileSystemEntries($one)) { $todo.Push($entry) } }
        }
    }
    # Where a path really is, when a parent folder is a link.
    function Resolve-Real([string]$Path) {
        $real = [IO.Path]::GetFullPath($Path)
        for ($turn = 0; $turn -lt 32; $turn++) {
            $at = [IO.Path]::GetPathRoot($real)
            $rest = @($real.Substring($at.Length).Split('\') | Where-Object { $_ })
            $moved = $false
            for ($i = 0; $i -lt $rest.Count; $i++) {
                $at = Join-Path $at $rest[$i]
                if (!(Test-Link $at)) { continue }
                $target = [string]@((Get-Item -LiteralPath $at -Force).Target)[0]
                # Not every special folder leads elsewhere. Synced folders do not.
                if (!$target) { continue }
                if (![IO.Path]::IsPathRooted($target)) { $target = Join-Path (Split-Path -Parent $at) $target }
                foreach ($name in @($rest | Select-Object -Skip ($i + 1))) { $target = Join-Path $target $name }
                $real = [IO.Path]::GetFullPath($target)
                $moved = $true
                break
            }
            if (!$moved) { return $real.TrimEnd('\') }
        }
        throw "Too many links in $Path"
    }
    function Stop-AtLink([string]$Path) {
        Stop-Install ("Found a link, or a folder that is no longer where it was installed: $Path`n" +
            "Following it could change files that are not part of Pressure One. Nothing was changed.`n" +
            'Put the real folder back, or remove the link yourself, then run this again.')
    }
    # Runs before anything is moved or deleted. Nothing this script owns may be a link, at any depth,
    # and the folder must still really be where it was installed.
    function Assert-Place {
        if (Test-Link $root) { Stop-AtLink $root }
        if (Test-Link $owner) { Stop-AtLink $owner }
        if (!(Test-Path -LiteralPath $owner -PathType Leaf) -or [IO.File]::ReadAllText($owner) -cnotmatch '^Pressure One installer') { return }
        # Every link first, so nothing below reads through one.
        $link = Find-Link $root
        if ($link) { Stop-AtLink $link }
        switch (Get-Ownership) {
            'no' { return }
            'unclear' {
                Stop-Install ("Cannot tell whether $root holds a Pressure One install. Its records are incomplete or do not fit together.`n" +
                    "Nothing was changed. Choose a new or empty folder with -InstallDir. If you are sure nothing in there is yours, delete it yourself.")
            }
        }
        if (@([IO.File]::ReadAllLines($owner)) -notcontains "path $(Resolve-Real $root)") { Stop-AtLink $root }
    }
    # Delete a folder this run made. A link inside goes, and what it leads to stays.
    function Remove-Tree([string]$Path) {
        if (!(Test-Link $Path) -and [IO.Directory]::Exists($Path)) {
            foreach ($entry in [IO.Directory]::GetFileSystemEntries($Path)) { Remove-Tree $entry }
        }
        if ([IO.Directory]::Exists($Path) -or ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::Directory)) {
            [IO.Directory]::Delete($Path)
        } else { [IO.File]::Delete($Path) }
    }

    # Delete only the files a release put there, so anything else in the folder survives.
    # Returns whether the folder is gone.
    function Remove-Listed([string]$Folder, $Record) {
        if (!(Test-Path -LiteralPath $Folder)) { return $true }
        $link = Find-Link $Folder
        if ($link) { Stop-AtLink $link }
        $groups = @($Record.files | Where-Object { Test-SafeName $_ } | Group-Object { $at = $_.LastIndexOf('/'); if ($at -lt 0) { '' } else { $_.Substring(0, $at) } })
        $before = [IO.Directory]::GetCurrentDirectory()
        try {
            foreach ($group in $groups) {
                $place = if ($group.Name) { Join-Path $Folder $group.Name.Replace('/', '\') } else { $Folder }
                if (![IO.Directory]::Exists($place)) { continue }
                # Windows does not let anyone rename a folder that a program is in, or one above it. So stay
                # in it, then check that no folder on the way is a link, then delete.
                [IO.Directory]::SetCurrentDirectory($place)
                $step = $place
                while ($step.Length -ge $Folder.Length) {
                    if (Test-Link $step) {
                        Stop-Install ("Stopped: $step was replaced by a link while files were being removed.`n" +
                            'Nothing outside Pressure One was touched. Put the folder back and run this again.')
                    }
                    $step = Split-Path -Parent $step
                }
                foreach ($name in $group.Group) {
                    $path = Join-Path $place $name.Substring($name.LastIndexOf('/') + 1)
                    if (![IO.File]::Exists($path)) { continue }
                    try { [IO.File]::Delete($path) } catch { Write-Verbose "In use: $path" }
                }
            }
        } finally { [IO.Directory]::SetCurrentDirectory($before) }
        # Empty folders of the release, the deepest first. Never into a link.
        $folders = @($groups | ForEach-Object { $one = $_.Name; while ($one) { $one; $at = $one.LastIndexOf('/'); $one = if ($at -lt 0) { '' } else { $one.Substring(0, $at) } } } |
                Sort-Object -Unique | Sort-Object Length -Descending | ForEach-Object { Join-Path $Folder $_.Replace('/', '\') }) + $Folder
        foreach ($path in $folders) {
            if ([IO.Directory]::Exists($path) -and !(Test-Link $path) -and ![IO.Directory]::GetFileSystemEntries($path).Count) { [IO.Directory]::Delete($path) }
        }
        !(Test-Path -LiteralPath $Folder)
    }

    function Get-TopEntry($Record) { @($Record.files | ForEach-Object { $_.Split('/')[0] } | Sort-Object -Unique) }

    # Put back what a stopped or failed swap moved. Safe to run twice.
    function Undo-Swap($Journal) {
        if (!(Test-Journal $Journal)) { Stop-Install "The record of an interrupted install is damaged: $journalFile. Nothing was changed." }
        $backup = Join-Path $root $Journal.backup
        foreach ($name in $Journal.new) {
            $there = Join-Path $app $name
            $from = Join-Path $Journal.from $name
            $isNew = $Journal.old -notcontains $name -or (Test-Path -LiteralPath (Join-Path $backup $name))
            if ($isNew -and (Test-Path -LiteralPath $there) -and !(Test-Path -LiteralPath $from)) { Move-Entry $there $from }
        }
        foreach ($name in $Journal.old) {
            $kept = Join-Path $backup $name
            if (Test-Path -LiteralPath $kept) { Move-Entry $kept (Join-Path $app $name) }
        }
        foreach ($folder in $backup, $app) {
            if ((Test-Path -LiteralPath $folder) -and !@(Get-ChildItem -LiteralPath $folder -Force).Count) { [IO.Directory]::Delete($folder) }
        }
        $receipt = Join-Path $app $Journal.receipt
        if (Test-Path -LiteralPath $receipt) { [IO.File]::Delete($receipt) }
        foreach ($pair in @($currentFile, $Journal.current), @($previousFile, $Journal.previous)) {
            if ($pair[1]) { Write-Json $pair[0] $pair[1] } else { [IO.File]::Delete($pair[0]) }
        }
        [IO.File]::Delete($journalFile)
    }

    # Move the release in $From into the app folder and the old one out, entry by entry, as the
    # app's updater does: Windows lets a running agent connection's program move, but not its folder.
    function Invoke-Swap([string]$From, $Record) {
        $old = Read-Json $currentFile
        $before = Read-Json $previousFile
        $id = [guid]::NewGuid().ToString('N')
        # The editor knows this folder name and the .clients file: an agent connection started from
        # the old program keeps working (crates/ipc, retained_cli).
        $backup = "rollback-studio-$id"
        $oldEntries = @()
        if ($old) { $oldEntries = @(Get-TopEntry $old | Where-Object { Test-Path -LiteralPath (Join-Path $app $_) }) }
        $newEntries = @(Get-TopEntry $Record)
        foreach ($name in $newEntries) {
            if ($oldEntries -notcontains $name -and (Test-Path -LiteralPath (Join-Path $app $name))) {
                Stop-Install "There is a file this script did not install at $(Join-Path $app $name). Move it away and try again. Nothing was changed."
            }
        }
        $journal = [pscustomobject]@{ backup = $backup; from = $From; old = $oldEntries; new = $newEntries; receipt = ".clients-$id"; current = $old; previous = $before }
        Write-Json $journalFile $journal
        try {
            $null = New-Item -ItemType Directory -Force -Path $app, (Join-Path $root $backup)
            $cli = Join-Path $app 'suhina-cli.exe'
            $clients = @(Get-Process -Name suhina-cli -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $cli } |
                    ForEach-Object { "$($_.Id) $($_.StartTime.ToFileTimeUtc())" })
            if ($clients.Count) { [IO.File]::WriteAllLines((Join-Path $app $journal.receipt), [string[]]$clients) }
            foreach ($name in $oldEntries) { Move-Entry (Join-Path $app $name) (Join-Path (Join-Path $root $backup) $name) }
            foreach ($name in $newEntries) { Move-Entry (Join-Path $From $name) (Join-Path $app $name) }
            if (!(Test-Intact $Record)) { throw 'The installed programs differ from the release.' }
        } catch {
            Undo-Swap $journal
            Stop-Install "Could not put the new version in place, so the old one is back. $($_.Exception.Message)"
        }
        Write-Json $currentFile $Record
        if ($old) {
            $old | Add-Member -NotePropertyName folder -NotePropertyValue $backup -Force
            Write-Json $previousFile $old
        } else {
            [IO.Directory]::Delete((Join-Path $root $backup))
        }
        [IO.File]::Delete($journalFile)
        if ($before -and $old) {
            if (Remove-Listed (Join-Path $root $before.folder) $before) {
                $receipt = Join-Path $app ('.clients-' + $before.folder.Substring('rollback-studio-'.Length))
                if (Test-Path -LiteralPath $receipt) { [IO.File]::Delete($receipt) }
            }
        }
    }

    function Set-Shortcut {
        try {
            $shell = New-Object -ComObject WScript.Shell
            $exe = Join-Path $app 'Pressure.exe'
            if ((Test-Link $shortcut) -or ((Test-Path -LiteralPath $shortcut) -and $shell.CreateShortcut($shortcut).TargetPath -ne $exe)) {
                Say 'Left the existing Start menu entry for another copy alone.'
                return
            }
            $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $shortcut)
            $link = $shell.CreateShortcut($shortcut)
            $link.TargetPath = $exe
            $link.WorkingDirectory = $app
            $link.Description = 'Pressure One'
            $link.Save()
        } catch {
            Result "Could not add the Start menu entry. Open $app\Pressure.exe instead."
        }
    }
    function Remove-Shortcut {
        try {
            if (!(Test-Link $shortcut) -and (Test-Path -LiteralPath $shortcut) -and
                (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath -eq (Join-Path $app 'Pressure.exe')) {
                [IO.File]::Delete($shortcut)
            }
        } catch { Result "Could not check the Start menu entry: $shortcut" }
    }

    # Whether this version has the setup command, without running it: only those know this address.
    function Test-Setup {
        $path = Join-Path $app 'pressure-runtime.exe'
        (Test-Path -LiteralPath $path) -and
            [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($path)).Contains('https://mcp.openrouter.ai/mcp')
    }

    # Run pressure-runtime and return its answer and exit code. 124 is a timeout, 125 did not start.
    function Invoke-Setup([string]$Arguments) {
        $start = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $app 'pressure-runtime.exe'), $Arguments
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.RedirectStandardInput = $true
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        $start.StandardOutputEncoding = $utf8
        try {
            $process = [Diagnostics.Process]::Start($start)
            $process.StandardInput.Close()
            $text = $process.StandardOutput.ReadToEndAsync()
            $null = $process.StandardError.ReadToEndAsync()
            if (!$process.WaitForExit(60000)) {
                $process.Kill()
                return [pscustomobject]@{ Code = 124; Text = '' }
            }
            [pscustomobject]@{ Code = $process.ExitCode; Text = $text.Result.TrimEnd() }
        } catch { [pscustomobject]@{ Code = 125; Text = '' } }
    }

    function Invoke-SetupCheck {
        if (!(Test-Setup)) { Say 'This version has no setup check. It comes with Beta 5.'; return }
        $answer = Invoke-Setup 'setup check'
        if ($answer.Text) { Say $answer.Text } else { Say 'The setup check did not finish.' }
    }

    # The steps of setup undo's answer, or nothing unless the whole answer is valid JSON in the one
    # shape the worker prints: a flat object with a numeric schema 1 and a list of steps, each with an
    # id and a state. PowerShell 7 alone would also take JSON with mistakes in it.
    function Read-Undo([string]$Text) {
        $string = '"(?:[^"\\\x00-\x1f]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))*"'
        $plain = "(?:$string|true|false|null|-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?)"
        $flat = "\{(?:${string}:$plain(?:,${string}:$plain)*)?\}"
        $step = "\{${string}:(?:$plain|$flat)(?:,${string}:(?:$plain|$flat))*\}"
        $steps = "`"steps`":\[(?:$step(?:,$step)*)?\]"
        $member = "${string}:$plain"
        if ($Text -cnotmatch "\A\{(?:$member,)*$steps(?:,$member)*\}\z" -or
            $Text -cnotmatch "\A\{(?:(?:$member|$steps),)*`"schema`":1(?:,(?:$member|$steps))*\}\z") { return $null }
        try {
            $answer = $Text | ConvertFrom-Json
            if ($answer.schema -isnot [int] -and $answer.schema -isnot [long]) { return $null }
            $list = @($answer.steps)
            foreach ($one in $list) { if (!($one.id -is [string] -and $one.id) -or !($one.state -is [string] -and $one.state)) { return $null } }
            return , $list
        } catch { return $null }
    }

    # Another copy in the usual place, or the one the Start menu opens, or one that is running.
    function Find-OtherCopy {
        $paths = @(Join-Path $env:LOCALAPPDATA 'Programs\Pressure One\app\Pressure.exe')
        try {
            if (Test-Path -LiteralPath $shortcut) { $paths += (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath }
        } catch { Write-Verbose 'Cannot read the Start menu entry.' }
        $paths += @(Get-Process -Name Pressure -ErrorAction SilentlyContinue | ForEach-Object { $_.Path })
        $paths | Where-Object {
            $_ -and (Split-Path -Leaf $_) -eq 'Pressure.exe' -and $_ -ne (Join-Path $app 'Pressure.exe') -and (Test-Path -LiteralPath $_)
        } | Select-Object -First 1
    }

    # Unpack into staging and describe it. Everything that can fail happens before the swap.
    function Expand-Release([string]$Zip, [string]$Folder, [string]$Name, [string]$Sha) {
        $source = [IO.Compression.ZipFile]::OpenRead($Zip)
        try {
            $list = @()
            $total = [long]0
            foreach ($entry in $source.Entries) {
                $path = $entry.FullName
                if ($path.EndsWith('/')) { continue }
                if (!$path.StartsWith($top) -or $path -match '(^|/)\.\.?(/|$)|[\\:*?"<>|]|[. ](/|$)|//') { throw "Unexpected name in the archive: $path" }
                $list += $path.Substring($top.Length)
                $total += $entry.Length
            }
            foreach ($program in $programs) { if ($list -notcontains $program) { throw "The archive has no $program" } }
            if ((Get-FreeByte $root) -lt $total + 50MB) { throw 'Not enough disk space.' }
            foreach ($relative in $list) {
                $target = Join-Path $Folder $relative
                $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $target))
                [IO.Compression.ZipFileExtensions]::ExtractToFile($source.GetEntry($top + $relative), $target)
            }
        } finally { $source.Dispose() }
        $hashes = [ordered]@{}
        foreach ($program in $programs) {
            $target = Join-Path $Folder $program
            # What a browser writes, so SmartScreen checks the app at first launch.
            try { Set-Content -LiteralPath $target -Stream Zone.Identifier -Value "[ZoneTransfer]", "ZoneId=3" } catch { Write-Verbose 'No streams on this disk.' }
            $hashes[$program] = Get-Sha $target
        }
        [pscustomobject]@{ version = $Name; sha256 = $Sha; files = $list; programs = [pscustomobject]$hashes }
    }

    $lock = $null
    $scratch = $null
    $owner = Join-Path $root '.pressure-one-installer'
    $ownerLine = 'Pressure One installer 2'
    $lockFile = Join-Path $root 'install.lock'
    # Whether a record is complete: a version, the five programs with their hashes, and a list that
    # names nothing outside the app folder.
    function Test-Record($Record) {
        try {
            if ($Record.version -cnotmatch '^[0-9A-Za-z.-]+$' -or $Record.sha256 -cnotmatch '^[0-9a-f]{64}$') { return $false }
            $names = @($Record.programs.PSObject.Properties.Name)
            if ($names.Count -ne $programs.Count) { return $false }
            foreach ($name in $programs) {
                if ($names -notcontains $name -or $Record.programs.$name -cnotmatch '^[0-9a-f]{64}$' -or @($Record.files) -notcontains $name) { return $false }
            }
            foreach ($name in $Record.files) { if (!(Test-SafeName $name)) { return $false } }
            $true
        } catch { $false }
    }
    function Test-SafeName([string]$Name) { $Name -and $Name -notmatch '^[\\/]|\\|:|(^|/)\.{1,2}(/|$)|//|/$' }
    function Test-Journal($Journal) {
        try {
            if ($Journal.backup -cnotmatch '^rollback-studio-[0-9a-f]{32}$' -or $Journal.receipt -cnotmatch '^\.clients-[0-9a-f]{32}$') { return $false }
            $from = [string]$Journal.from
            if (!$from.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase) -or
                $from.Substring($root.Length + 1) -cnotmatch "^(rollback-studio-[0-9a-f]{32}|try-$($script:ownerId)-[0-9a-f]{32}\\files)$") { return $false }
            foreach ($name in @($Journal.old) + @($Journal.new)) { if (!(Test-SafeName $name) -or $name.Contains('/')) { return $false } }
            if ($Journal.current -and !(Test-Record $Journal.current)) { return $false }
            if ($Journal.previous -and (!(Test-Record $Journal.previous) -or $Journal.previous.folder -cnotmatch '^rollback-studio-[0-9a-f]{32}$')) { return $false }
            $true
        } catch { $false }
    }
    # Ownership is the marker together with records that fit it. The marker holds where the folder is
    # and an ID that this script's other names carry. 'yes', 'no', or 'unclear' when there is a marker
    # but the rest does not fit: then nobody knows, and nothing may be changed.
    $script:ownerId = ''
    $script:handle = $null
    function Get-Ownership {
        if (!(Test-Path -LiteralPath $owner -PathType Leaf)) { return 'no' }
        $lines = @([IO.File]::ReadAllLines($owner))
        if ($lines -cnotcontains $ownerLine) { return 'no' }
        $ids = @($lines | Where-Object { $_ -cmatch '^id [0-9a-f]{32}$' })
        if ($ids.Count -ne 1) { return 'unclear' }
        $script:ownerId = $ids[0].Substring(3)
        $ownerId = $script:ownerId
        try {
            $now = Read-Json $currentFile
            $kept = Read-Json $previousFile
            $journal = Read-Json $journalFile
        } catch { return 'unclear' }
        if ((Test-Path -LiteralPath $journalFile) -and !(Test-Journal $journal)) { return 'unclear' }
        if ((Test-Path -LiteralPath $currentFile) -and !(Test-Record $now)) { return 'unclear' }
        if ((Test-Path -LiteralPath $previousFile) -and (!(Test-Record $kept) -or $kept.folder -cnotmatch '^rollback-studio-[0-9a-f]{32}$')) { return 'unclear' }
        if ($now -or $journal) { return 'yes' }
        # No version is recorded, as after a first install that was cut off. Then there may be nothing
        # here but this script's own working folders.
        foreach ($entry in Get-ChildItem -LiteralPath $root -Force) {
            if ($script:handle -and $entry.FullName -eq $lockFile) { continue }
            if ($entry.FullName -ne $owner -and $entry.Name -cnotmatch "^try-$ownerId-[0-9a-f]{32}$") { return 'unclear' }
        }
        'yes'
    }
    # Whether this script made the folder. Nothing is locked, recovered or removed before this is sure.
    function Test-Owned { (Get-Ownership) -eq 'yes' }
    # A folder that is not ours yet must be new or empty, so no file of the person's can be in the way.
    function Assert-Folder {
        if (Test-Owned) { return }
        if ((Test-Path -LiteralPath $root -PathType Leaf) -or
            ((Test-Path -LiteralPath $root) -and @(Get-ChildItem -LiteralPath $root -Force).Count)) {
            Stop-Install ("There is already something this script did not install in $root. Nothing was changed.`n" +
                'Choose a new or empty folder with -InstallDir, or move what is there away.')
        }
    }
    # Only runs that change something get here.
    function Open-Root {
        Assert-Folder
        try {
            $made = !(Test-Path -LiteralPath $root)
            $null = New-Item -ItemType Directory -Force -Path $root
            if (!(Test-Owned)) {
                $script:ownerId = [guid]::NewGuid().ToString('N')
                [IO.File]::WriteAllLines($owner, [string[]]@($ownerLine, "id $script:ownerId", "path $(Resolve-Real $root)", $(if ($made) { 'made the folder' } else { '' })))
            }
            # Made new by this run and deleted by Windows when it ends, even if it is killed. One that is
            # already there belongs to another run, or to someone else, and is left alone.
            $script:handle = New-Object IO.FileStream $lockFile, ([IO.FileMode]::CreateNew), ([IO.FileAccess]::ReadWrite), ([IO.FileShare]::None), 4096, ([IO.FileOptions]::DeleteOnClose)
        } catch [IO.IOException] {
            Stop-Install "Cannot use $root. Another install may be running, or there is a file of that name already: $lockFile" 2
        } catch {
            Stop-Install "Cannot write to $root. Choose another folder with -InstallDir."
        }
        $script:handle
        $journal = Read-Json $journalFile
        if ($journal) {
            Undo-Swap $journal
            Say 'Undid an install that was interrupted earlier.'
        }
        Get-ChildItem -LiteralPath $root -Directory -Force | Where-Object { $_.Name -cmatch "^try-$($script:ownerId)-[0-9a-f]{32}$" } | ForEach-Object {
            Say "An earlier run was cut off and left this folder. You can delete it: $($_.FullName)"
        }
    }
    # A new folder for this run alone.
    function New-Scratch {
        $path = Join-Path $root ("try-$($script:ownerId)-" + [guid]::NewGuid().ToString('N'))
        $null = New-Item -ItemType Directory -Path $path
        $path
    }

    try {
        if ($Skill) {
            $set = 'SKILL.md', 'references/troubleshooting.md', 'agents/openai.yaml', 'scripts/setup_mcp.py'
            # The skill this script belongs to. test_install.py checks that these match the files in the repository.
            $pins = '30d0d8c3a70830b6135c26747103f297feecb2bdfe6358bd3ac0033b86353372  SKILL.md',
            'd774a804273f4e466dc18884d32c23e8c4ae54b61b23d86e98cd0fa185ccd511  references/troubleshooting.md',
            '2271227736110fca1edafa516ecd5ea60c45fc52aa8f5eca0bf7e694601b513c  agents/openai.yaml',
            '51a2116d7b1914badfa53ae15b002e111ebac2199653788a11ddbacc424b3ce8  scripts/setup_mcp.py'
            # The same profiles that Claude Code and Codex use.
            foreach ($name in 'CLAUDE_CONFIG_DIR', 'CODEX_HOME') {
                $value = [Environment]::GetEnvironmentVariable($name)
                if ($value -and $value -notmatch '^([A-Za-z]:[\\/]|\\\\)') { Stop-Install "$name must be a full path. Nothing was changed." }
            }
            $claude = if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { Join-Path $env:USERPROFILE '.claude' }
            $codex = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $env:USERPROFILE '.agents' }
            $bases = @()
            if ($Skill -ne 'codex') { $bases += Join-Path $claude 'skills' }
            if ($Skill -ne 'claude') { $bases += Join-Path $codex 'skills' }
            if ($DryRun) {
                foreach ($base in $bases) { Result "Would write the pressure-one-setup skill to $base" }
                return 0
            }
            $temp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
            $work = @()
            try {
                foreach ($file in $set) {
                    $target = Join-Path $temp $file
                    $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target)
                    try { Get-Web "$raw/$file" $target } catch { Stop-Install 'Could not download the whole skill. Nothing was changed.' }
                    if (!(Get-Item -LiteralPath $target).Length) { Stop-Install 'Could not download the whole skill. Nothing was changed.' }
                }
                foreach ($pin in $pins) {
                    if ((Get-Sha (Join-Path $temp $pin.Substring(66))) -ne $pin.Substring(0, 64)) {
                        Stop-Install ("The skill files do not belong to this version of the script. They may have just been updated. Nothing was changed.`n" +
                            'Get this script again in a few minutes and retry.')
                    }
                }
                # Check every folder before touching any. The record names each file with its SHA-256.
                foreach ($base in $bases) {
                    $place = Join-Path $base 'pressure-one-setup'
                    if (!(Test-Path -LiteralPath $place)) { continue }
                    $item = Get-Item -LiteralPath $place -Force
                    $ours = $item.PSIsContainer -and !(Find-Link $place)
                    if ($ours) {
                        # Without a record it is someone else's copy, even an identical one.
                        $recordFile = Join-Path $place '.installed'
                        $lines = @(if (Test-Path -LiteralPath $recordFile) { [IO.File]::ReadAllLines($recordFile) })
                        if (!$lines.Count) { $ours = $false }
                        foreach ($found in @(Get-ChildItem -LiteralPath $place -Recurse -File -Force)) {
                            $name = $found.FullName.Substring($place.Length + 1).Replace('\', '/')
                            if ($name -eq '.installed') { continue }
                            if ($set -notcontains $name) { $ours = $false; break }
                            if ($lines -cnotcontains "$(Get-Sha $found.FullName)  $name") { $ours = $false; break }
                        }
                    }
                    if (!$ours) {
                        Stop-Install ("The skill in $place was changed, or this script did not install it. Nothing was changed.`n" +
                            'Move that folder somewhere else to keep your changes, then run this again.') 2
                    }
                }
                [IO.File]::WriteAllLines((Join-Path $temp '.installed'), [string[]]@($set | ForEach-Object { "$(Get-Sha (Join-Path $temp $_))  $_" }))
                # Prepare complete copies beside their places, then swap them in by renaming.
                try {
                    foreach ($base in $bases) {
                        $null = New-Item -ItemType Directory -Force -Path $base
                        $one = [pscustomobject]@{
                            Base = $base; Place = Join-Path $base 'pressure-one-setup'; Swapped = $false; Kept = $false
                            Folder = Join-Path $base ('.pressure-one-setup-' + [guid]::NewGuid().ToString('N'))
                        }
                        $null = New-Item -ItemType Directory -Path $one.Folder
                        $work += $one
                        Copy-Item -LiteralPath $temp -Destination (Join-Path $one.Folder 'new') -Recurse
                    }
                    foreach ($one in $work) {
                        if (Test-Path -LiteralPath $one.Place) {
                            [IO.Directory]::Move($one.Place, (Join-Path $one.Folder 'old'))
                            $one.Kept = $true
                        }
                        [IO.Directory]::Move((Join-Path $one.Folder 'new'), $one.Place)
                        $one.Swapped = $true
                    }
                } catch {
                    $reason = $_.Exception.Message
                    foreach ($one in $work) {
                        if ($one.Swapped) { [IO.Directory]::Move($one.Place, (Join-Path $one.Folder 'new')) }
                        if ($one.Kept) { [IO.Directory]::Move((Join-Path $one.Folder 'old'), $one.Place); $one.Kept = $false }
                    }
                    Stop-Install "Could not put the skill in place. The copies you had are back. $reason"
                }
                foreach ($one in $work) { $one.Kept = $false }
                foreach ($base in $bases) { Result "Installed the pressure-one-setup skill in $base. Start a new session to use it." }
            } finally {
                foreach ($one in $work) {
                    # A copy that could not be put back is never deleted.
                    if ($one.Kept) { Result "Your earlier copy of the skill is in $($one.Folder)" } else { Remove-Tree $one.Folder }
                }
                if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Recurse -Force }
            }
            return 0
        }

        Assert-Place
        $owned = Test-Owned
        if (!$DryRun -and $owned -and (Test-Path -LiteralPath $journalFile)) {
            Assert-Closed
            $lock = Open-Root
        }
        $current = if ($owned) { Read-Json $currentFile }
        $previous = if ($owned) { Read-Json $previousFile }

        if ($Uninstall) {
            if (!$current) { Result 'Pressure One was not installed by this script here. Nothing to remove.'; return 0 }
            Assert-Closed
            $users = @(Get-Process -Name suhina-cli, pressure-runtime -ErrorAction SilentlyContinue |
                    Where-Object { $_.Path -and $_.Path.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase) })
            if ($users.Count) { Stop-Install 'An agent is still connected to Pressure One. Close Claude Code, Codex and similar apps, then run this again. Nothing was changed.' 2 }
            # setup undo covers the whole account, so another copy's connections would go too.
            $other = if (!$Agents -and (Test-Setup)) { Find-OtherCopy }
            if ($other) {
                Stop-Install ("Another copy of Pressure One is at $(Split-Path -Parent $other)`n" +
                    "Removing this one can also remove the agent connections setup made for that copy. Nothing was changed.`n" +
                    "Run this again with one of these:`n" +
                    "  -Uninstall -Agents remove   remove the connections too`n" +
                    '  -Uninstall -Agents keep     leave the connections alone') 2
            }
            $undo = $Agents -ne 'keep' -and (Test-Setup)
            if ($DryRun) {
                Result "Would remove $app, the version kept for rollback and the Start menu entry. Projects and settings stay."
                if ($undo) { Result 'Would first remove the Claude Code and Codex connections that setup added.' }
                return 0
            }
            if (!$lock) { $lock = Open-Root }
            $left = @()
            if ($undo) {
                $answer = Invoke-Setup 'setup undo --json'
                $again = "Close Claude Code and Codex and run this again. To remove Pressure One anyway and leave those`n" +
                    'connections in place, use -Uninstall -Agents keep'
                $steps = Read-Undo $answer.Text
                if ($null -eq $steps -or 0, 1, 2 -notcontains $answer.Code) {
                    Stop-Install "Could not tell whether the agent connections were removed. Pressure One is still installed.`n$again"
                }
                $left = @($steps | Where-Object { $_.state -ceq 'changed' } | ForEach-Object { $_.id })
                $open = @($steps | Where-Object { 'ready', 'skipped', 'changed' -cnotcontains $_.state } | ForEach-Object { $_.id })
                if ($open.Count -or $answer.Code -eq 1 -or ($answer.Code -eq 2 -and !$left.Count)) {
                    $names = if ($open.Count) { $open -join ' ' } else { 'unknown' }
                    Stop-Install "These agent connections could not be removed: $names`nPressure One is still installed.`n$again"
                }
            }
            Assert-Place
            Remove-Shortcut
            if (Test-Path -LiteralPath $app) {
                # Copies the app's own updater moved aside, and connection notes.
                Get-ChildItem -LiteralPath $app -File -Force | Where-Object {
                    $_.Name -match '^\.clients-[0-9a-f]{32}$' -or ($_.Name -match '^(.+)\.old\d*$' -and $programs -contains $Matches[1])
                } | ForEach-Object { [IO.File]::Delete($_.FullName) }
            }
            $gone = Remove-Listed $app $current
            if ($previous) {
                if (Remove-Listed (Join-Path $root $previous.folder) $previous) { [IO.File]::Delete($previousFile) } else { $gone = $false }
            }
            if ($gone) { [IO.File]::Delete($currentFile) } else { Result "Left files that are not part of Pressure One in $root" }
            Result 'Removed Pressure One. Your projects, settings, saved keys and stem model are still here.'
            if (!$undo) {
                Say 'If you connected an agent, remove the entries too:'
                Say '  claude mcp remove pressure_live; claude mcp remove pressure'
                Say '  codex mcp remove pressure_live; codex mcp remove pressure'
            } elseif ($left.Count) {
                Result "These agent connections were changed after setup, so they were left: $($left -join ' ')"
            } else {
                Say 'Removed the agent connections that setup added.'
            }
            return 0
        }

        if ($Rollback) {
            if (!$previous) { Stop-Install 'There is no earlier version to go back to.' }
            Assert-Closed
            if ($previous.folder -notmatch '^rollback-studio-[0-9a-f]{32}$' -or !(Test-Intact $previous (Join-Path $root $previous.folder))) {
                Stop-Install ("The earlier version is damaged or incomplete, so it was not put back. The installed version is unchanged.`n" +
                    'Install the version you want with -Version instead.')
            }
            if ($DryRun) { Result "Would go back from $($current.version) to $($previous.version)."; return 0 }
            if (!$lock) { $lock = Open-Root }
            Assert-Place
            $from = Join-Path $root $previous.folder
            Invoke-Swap $from $previous
            Result "Pressure One $($previous.version) is back. Projects saved by the newer version may not open in it."
            Say "Programs are in: $app"
            return 0
        }

        Assert-Folder
        $pinned = [bool]$Version
        $Version = $Version -replace '^pressure-one-v', ''
        if ($Version -match '[^0-9A-Za-z.-]') { Stop-Install "That is not a version: $Version" }
        $size = [long]0
        if ($Archive) {
            $Archive = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Archive)
            if (!(Test-Path -LiteralPath $Archive -PathType Leaf)) { Stop-Install "Cannot find $Archive" }
            if (!$Checksums) { $Checksums = Join-Path (Split-Path -Parent $Archive) 'SHA256SUMS' }
            if (!(Test-Path -LiteralPath $Checksums -PathType Leaf)) { Stop-Install "Cannot find $Checksums. Use -Checksums to say where it is." }
            if (!$Version) { $Version = 'local' }
            $size = (Get-Item -LiteralPath $Archive).Length
        } elseif (!$pinned) {
            Say 'Looking for the newest release...'
            try { $list = Invoke-RestMethod -Uri $api -UseBasicParsing -TimeoutSec 60 -UserAgent 'pressure-one-installer' } catch {
                Stop-Install 'Could not reach GitHub. Nothing was changed. Check your connection and try again.'
            }
            $release = Find-Release $list
            if (!$release) { Stop-Install "GitHub lists no release with $asset. Nothing was changed." }
            $Version = $release.Version
            $size = $release.Size
        }

        if (!$Archive -and $current) {
            $key = Get-VersionKey $Version
            $have = Get-VersionKey $current.version
            if (!$pinned -and $have -and [string]::CompareOrdinal($have, $key) -gt 0) {
                Result "Pressure One $($current.version) is installed, which is newer than $Version. Nothing changed."
                return 0
            }
            if ($current.version -eq $Version -and (Test-Intact $current)) {
                Result "Pressure One $Version is already installed in $app. Nothing changed."
                Say "Programs are in: $app"
                return 0
            }
        }
        Assert-Closed

        if (!$size) {
            try {
                $head = Invoke-WebRequest -Uri "$files/pressure-one-v$Version/$asset" -Method Head -UseBasicParsing -TimeoutSec 60 -UserAgent 'pressure-one-installer'
                $size = [long]($head.Headers['Content-Length'] | Select-Object -First 1)
            } catch { Stop-Install "Could not find $asset in release $Version, or GitHub is out of reach. Nothing was changed." }
        }
        # Room for the archive and the unpacked app. The old version stays where it is.
        $need = $size * 5
        $free = Get-FreeByte $root
        if ($free -lt $need) {
            Stop-Install ('Not enough disk space: {0:n0} MB needed, {1:n0} MB free. Nothing was changed.' -f ($need / 1e6), ($free / 1e6))
        }
        if ($DryRun) {
            Result ('Would install Pressure One {0} ({1:n0} MB download) in {2}.' -f $Version, ($size / 1e6), $app)
            if ($current) { Result "Would keep $($current.version) for -Rollback." }
            return 0
        }

        if (!$lock) { $lock = Open-Root }
        $current = Read-Json $currentFile
        $scratch = New-Scratch
        if (!$Archive) {
            $Archive = Join-Path $scratch $asset
            $Checksums = Join-Path $scratch 'SHA256SUMS'
            Say ('Downloading Pressure One {0}, {1:n0} MB...' -f $Version, ($size / 1e6))
            try {
                Get-Web "$files/pressure-one-v$Version/SHA256SUMS" $Checksums
                Get-Web "$files/pressure-one-v$Version/$asset" $Archive
            } catch { Stop-Install 'The download did not finish. Nothing was changed.' }
        }
        $want = @([IO.File]::ReadAllLines($Checksums) | Where-Object { $_ -match "^([0-9a-fA-F]{64})\s+\*?$([regex]::Escape($asset))\s*$" } |
                ForEach-Object { $_.Substring(0, 64).ToLowerInvariant() })
        if ($want.Count -ne 1) { Stop-Install "SHA256SUMS has no single entry for $asset. Nothing was changed." }
        $got = Get-Sha $Archive
        if ($got -ne $want[0]) {
            Stop-Install ("The download does not match its published SHA-256. Nothing was changed.`n  expected $($want[0])`n  received $got`n" +
                "Try again later. If it happens twice, report it: https://github.com/$repo/issues")
        }
        Say 'The SHA-256 matches the one published with the release.'
        if ($current -and $current.version -eq $Version -and $current.sha256 -eq $got -and (Test-Intact $current)) {
            Result "Pressure One $Version is already installed in $app. Nothing changed."
            Say "Programs are in: $app"
            return 0
        }

        $unpacked = Join-Path $scratch 'files'
        try { $record = Expand-Release $Archive $unpacked $Version $got } catch {
            Stop-Install "Could not unpack the release. Nothing was changed. $($_.Exception.Message)"
        }
        Assert-Closed
        Assert-Place
        Invoke-Swap $unpacked $record
        Set-Shortcut
        Result "Installed Pressure One $Version in $app"
        # The setup skill reads this line.
        Say "Programs are in: $app"
        if ($current) { Say "Kept $($current.version). Go back to it with -Rollback." }
        Invoke-SetupCheck
        Say @'

The first time you open it
  This beta is not signed, so Windows may show "Windows protected your PC". That is expected.
  1. Choose More info. Check that the app is Pressure.exe. The publisher shows as unknown.
  2. Choose Run anyway.
  The download matched the SHA-256 published with the release. If you would rather not go on,
  choose Don't run, then run this script again with -Uninstall.
  If Smart App Control blocks it, this beta cannot run on this PC. Leave Smart App Control on.
'@
        if ($Launch) { Start-Process -FilePath (Join-Path $app 'Pressure.exe') -WorkingDirectory $app }
        return 0
    } catch {
        $code = $_.Exception.Data['PressureOne']
        if (!$code) { $code = 1 }
        [Console]::Error.WriteLine($_.Exception.Message)
        return $code
    } finally {
        if ($lock) {
            # Only what this run made. A journal still here means the files are needed to undo the swap next time.
            # Nothing through a link that appeared while this ran.
            $safe = try {
                $lines = @([IO.File]::ReadAllLines($owner))
                !(Test-Link $root) -and !(Test-Link $owner) -and $lines -ccontains "id $script:ownerId" -and $lines -contains "path $(Resolve-Real $root)"
            } catch { $false }
            if ($safe -and $scratch -and !(Test-Path -LiteralPath $journalFile) -and (Test-Path -LiteralPath $scratch)) {
                try { Remove-Tree $scratch } catch { Result "Could not delete $scratch" }
            }
            $lock.Dispose()
            # Windows deletes the lock on closing it. A virus scan can hold it for a moment longer.
            for ($turn = 0; $turn -lt 20 -and [IO.File]::Exists($lockFile); $turn++) { Start-Sleep -Milliseconds 100 }
            # Nothing installed any more: the mark goes, and the folder if it is empty and this script made it.
            # Only leftovers of earlier runs keep the mark, so the next run still knows them.
            if ($safe -and ![IO.File]::Exists($currentFile) -and ![IO.File]::Exists($previousFile) -and ![IO.File]::Exists($journalFile)) {
                $rest = @(Get-ChildItem -LiteralPath $root -Force | Where-Object { $_.FullName -ne $owner })
                if (!$rest.Count -or @($rest | Where-Object { $_.Name -cnotmatch "^try-$($script:ownerId)-[0-9a-f]{32}$" }).Count) { [IO.File]::Delete($owner) }
                if (!$rest.Count -and $lines -ccontains 'made the folder') { [IO.Directory]::Delete($root) }
            }
        }
    }
} $Version $InstallDir $Archive $Checksums $Launch $DryRun $Quiet $Rollback $Uninstall $Agents $Skill

$global:LASTEXITCODE = $outcome
# `exit` would close the window of someone who pasted the one-line command.
if ($PSCommandPath -and (Split-Path -Leaf $PSCommandPath) -eq 'install.ps1') { exit $outcome }
if ($outcome) { throw 'Pressure One setup stopped. The reason is above.' }
