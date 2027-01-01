#!/bin/sh
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Install Pressure One for the current user on macOS or Linux x86_64. No sudo.
#
#   sh install.sh [options]      or      curl -fsSL URL | sh -s -- [options]
#
# The app goes in ~/Applications (macOS) or ~/.local/share/pressure-one (Linux). The version it
# replaces is kept for --rollback. Projects, settings, keys and models live elsewhere and are
# never touched. The checksum comes from the same GitHub release as the download: it proves the
# file arrived whole and unchanged, not who built it. The builds have no Apple or Microsoft
# signature, so on macOS this script marks the app as downloaded, as a browser would, and the
# system makes its normal check the first time it opens.

set -u
umask 022

REPO=InTheta/pressure-one-studio
API="https://api.github.com/repos/$REPO/releases?per_page=100"
FILES="https://github.com/$REPO/releases/download"
RAW="https://raw.githubusercontent.com/$REPO/pressure/skills/pressure-one-setup"
PROGRAMS="Pressure pressure-runtime suhina-cli suhina-lua-runner suhina-plugin-host"

usage() {
    cat <<'EOF'
Install Pressure One for the current user. No administrator rights are needed.

  --version V       install this version, such as 0.1.0-beta.4 (default: the newest release)
  --dir FOLDER      install in this folder instead of the usual one
  --archive FILE    install a release archive you already have
  --checksums FILE  its SHA256SUMS (default: the one beside the archive)
  --launch          open Pressure One when done
  --dry-run         say what would happen and change nothing
  --quiet           print only problems and the result
  --rollback        go back to the version installed before this one
  --uninstall       remove the app, and leave projects and settings alone
  --agents WHAT     with --uninstall: remove or keep the agent connections setup added
  --skill WHO       only install the agent skill, for claude, codex or all

Exit codes: 0 done, 1 failed, 2 something needs you first (the message says what).
EOF
}

say() { [ "$quiet" = 1 ] || printf '%s\n' "$*"; }
result() { printf '%s\n' "$*"; }
problem() { printf '%s\n' "$*" >&2; }
die() { problem "$*"; exit 1; }
needs_you() { problem "$*"; exit 2; }

digest() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{print $1}'
}

# fetch URL FILE. A file cut short fails here or at the checksum.
fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl --fail --silent --show-error --location --proto "$protocols" --retry 2 --connect-timeout 20 \
            --speed-limit 1024 --speed-time 60 --output "$2" "$1"
    elif command -v wget >/dev/null 2>&1; then
        wget --quiet --tries=3 --timeout=60 --output-document="$2" "$1"
    else
        die "This needs curl or wget. On Ubuntu: sudo apt install curl"
    fi
}

# The size a server gives for URL, in bytes, or nothing.
remote_size() {
    if command -v curl >/dev/null 2>&1; then
        curl --fail --silent --location --head --proto "$protocols" --connect-timeout 20 "$1" 2>/dev/null
    else
        wget --spider --server-response --timeout=30 "$1" 2>&1
    fi | tr -d '\r' | awk '
        $1 ~ /^HTTP\// {ok = $2 == 200; n = 0}
        tolower($1) == "content-length:" {n = $2}
        END {if (ok && n) print n}'
}

free_kb() {
    probe=$1
    while [ ! -d "$probe" ]; do probe=$(dirname "$probe"); done
    df -Pk "$probe" | awk 'NR > 1 {for (i = 2; i <= NF; i++) if ($i ~ /^[0-9]+%$/) {print $(i - 1); exit}}'
}

# Room for the archive and the unpacked app. The old version stays where it is.
check_space() {
    need=$(($1 * 5 / 1024 + 1024))
    have=$(free_kb "$root")
    [ -z "$have" ] || [ "$have" -ge "$need" ] ||
        die "Not enough disk space: $((need / 1024)) MB needed, $((have / 1024)) MB free. Nothing was changed."
}

# The newest release that has both this system's archive and its checksums. A finished release
# comes before any beta. The quotes keep links in release notes out: those are escaped in JSON.
newest() {
    tr ',{}' '\n\n\n' <"$1" | sed -n 's/.*"browser_download_url": *"\([^"]*\)".*/\1/p' |
        awk -v base="$FILES/pressure-one-v" -v asset="$asset" '
            index($0, base) == 1 {
                n = split(substr($0, length(base) + 1), part, "/")
                if (n != 2) next
                if (part[2] == asset) archive[part[1]] = 1
                if (part[2] == "SHA256SUMS") sums[part[1]] = 1
            }
            END {
                for (v in archive) if (v in sums) {
                    k = key(v)
                    if (k > best) {best = k; pick = v}
                }
                print pick
            }
            '"$version_key"
}

# Beta 10 is newer than beta 9, and a finished release is newer than its betas.
# shellcheck disable=SC2016 # awk code
version_key='
function key(v,    n, p, stage, last) {
    if (v !~ /^[0-9]+\.[0-9]+\.[0-9]+(-(beta|rc)\.[0-9]+)?$/) return ""
    n = split(v, p, /[.-]/)
    stage = n == 3 ? 3 : (p[4] == "rc" ? 2 : 1)
    last = n == 3 ? 0 : p[5]
    return (final ? "" : (stage == 3 ? "1" : "0")) sprintf("%06d%06d%06d%d%06d", p[1], p[2], p[3], stage, last)
}'

is_older() {
    awk -v a="$1" -v b="$2" -v final=1 "BEGIN {exit !(key(a) != \"\" && key(a) < key(b))} $version_key"
}

meta() { cat "$root/$1/$2" 2>/dev/null; }

# Whether the five programs are the ones this script installed.
intact() {
    [ -f "$root/current/programs" ] || return 1
    while read -r sum name; do
        [ -f "$bin/$name" ] && [ "$(digest "$bin/$name")" = "$sum" ] || return 1
    done <"$root/current/programs"
}

editor_running() {
    if [ "$system" = macos ]; then
        # comm is the path it was started by. lsof also finds one started another way.
        ps -axo comm= | grep -Fxq -e "$bin/Pressure" ||
            [ -n "$(/usr/sbin/lsof -t -a -d txt -- "$bin/Pressure" 2>/dev/null)" ]
    else
        for link in /proc/[0-9]*/exe; do
            [ "$(readlink "$link" 2>/dev/null)" != "$bin/Pressure" ] || return 0
        done
        return 1
    fi
}

stop_if_running() {
    ! editor_running ||
        needs_you "Pressure One is open. Save your work, close it and run this again. Nothing was changed."
}

# Delete only the files a release put there, so anything else in the folder survives.
remove_listed() {
    [ -d "$1" ] || return 0
    if [ -f "$2" ]; then
        while IFS= read -r name; do
            case "/$name/" in */../*) continue ;; esac
            rm -f "$1/$name"
        done <"$2"
    fi
    find "$1" -depth -type d -empty -delete 2>/dev/null
    [ ! -d "$1" ] || problem "Left files that are not part of Pressure One in: $1"
}

list_files() { (cd "$1" && find . ! -type d | sed 's|^\./||' | LC_ALL=C sort); }

# Put the unpacked app $1 in place, described by $root/next. Two renames, and recover() finishes
# or undoes them if this stops between the two.
swap() {
    if [ -e "$app" ]; then
        mkdir "$root/aside" && cp "$root/current/"* "$root/aside/" && mv "$app" "$root/aside/app" || return 1
    fi
    if ! mv "$1" "$app"; then
        [ ! -d "$root/aside/app" ] || mv "$root/aside/app" "$app"
        rm -rf "$root/aside"
        return 1
    fi
    settle
}

settle() {
    if [ -d "$root/next" ]; then
        rm -rf "$root/current"
        mv "$root/next" "$root/current" || return 1
    fi
    [ -d "$root/aside" ] || return 0
    if [ "$system" = linux ]; then
        # Something the person saved in the app's folder stays with the app.
        list_files "$root/aside/app" | LC_ALL=C comm -23 - "$root/aside/files" | while IFS= read -r name; do
            [ ! -e "$app/$name" ] || continue
            mkdir -p "$(dirname "$app/$name")" && mv "$root/aside/app/$name" "$app/$name"
        done
    fi
    remove_listed "$root/previous/app" "$root/previous/files"
    if [ -d "$root/previous/app" ]; then
        mv "$root/previous" "$root/kept-$(date +%s)"
    else
        rm -rf "$root/previous"
    fi
    mv "$root/aside" "$root/previous"
}

# An earlier run was cut off: finish it when the new app is in place, or put the old one back.
recover() {
    if [ -d "$root/aside" ]; then
        if [ -e "$app" ] && [ -d "$root/aside/app" ]; then
            settle
        elif [ -d "$root/aside/app" ]; then
            mv "$root/aside/app" "$app" && rm -rf "$root/aside" "$root/next"
        else
            rm -rf "$root/aside" "$root/next"
        fi
        say "Finished or undid an install that was interrupted earlier."
    elif [ -d "$root/next" ]; then
        if [ -e "$app" ] && [ ! -d "$root/current" ]; then settle; else rm -rf "$root/next"; fi
    fi
}

# shellcheck disable=SC2329 # called by trap
finish() {
    code=$?
    trap - EXIT
    if [ "$locked" = 1 ]; then
        rm -rf "$root/staging" "$root/lock"
        rmdir "$root" 2>/dev/null
    fi
    exit "$code"
}

lock() {
    [ "$locked" = 0 ] || return 0
    mkdir -p "$root" || die "Cannot write to $root. Choose another folder with --dir."
    if ! mkdir "$root/lock" 2>/dev/null; then
        owner=$(cat "$root/lock/pid" 2>/dev/null)
        if [ -z "$owner" ] || kill -0 "$owner" 2>/dev/null; then
            needs_you "Another install is running. If it is not, delete this folder and try again: $root/lock"
        fi
    fi
    printf '%s\n' "$$" >"$root/lock/pid" || die "Cannot write to $root."
    locked=1
    rm -rf "$root/staging"
    recover
}

desktop_entry() {
    entry="${XDG_DATA_HOME:-$HOME/.local/share}/applications/pressure-one.desktop"
    if [ "$1" = remove ]; then
        ! grep -Fxq -e "X-Pressure-One-Folder=$root" "$entry" 2>/dev/null || rm -f "$entry"
        return 0
    fi
    if [ -e "$entry" ] && ! grep -Fxq -e "X-Pressure-One-Folder=$root" "$entry"; then
        say "Left the existing application menu entry alone: $entry"
        return 0
    fi
    mkdir -p "$(dirname "$entry")" && cat >"$entry" <<EOF || problem "Could not add the application menu entry."
[Desktop Entry]
Type=Application
Name=Pressure One
Comment=Audio workstation
Exec="$app/Pressure" %f
Icon=$app/pressure-one.png
Terminal=false
Categories=AudioVideo;Audio;
X-Pressure-One-Folder=$root
EOF
}

# Libraries the Linux build opens, as "file package".
linux_libraries() {
    cat <<'EOF'
libasound.so.2 libasound2t64
libdbus-1.so.3 libdbus-1-3
libssl.so.3 libssl3t64
libgcc_s.so.1 libgcc-s1
libEGL.so.1 libegl1
libGL.so.1 libgl1
libfontconfig.so.1 libfontconfig1
libwayland-client.so.0 libwayland-client0
libwayland-egl.so.1 libwayland-egl1
libxkbcommon.so.0 libxkbcommon0
libxkbcommon-x11.so.0 libxkbcommon-x11-0
libX11.so.6 libx11-6
libX11-xcb.so.1 libx11-xcb1
libXcursor.so.1 libxcursor1
libXi.so.6 libxi6
libXrender.so.1 libxrender1
EOF
}

missing_libraries() {
    known=$(PATH="$PATH:/sbin:/usr/sbin" ldconfig -p 2>/dev/null)
    [ -n "$known" ] || return 0
    linux_libraries | while read -r file package; do
        printf '%s\n' "$known" | grep -Fq -e "$file " || printf '%s ' "$package"
    done
}

# Whether this version has the setup command, without running it: only those know this address.
has_setup() { LC_ALL=C grep -aFq 'https://mcp.openrouter.ai/mcp' "$bin/pressure-runtime" 2>/dev/null; }

# macOS blocks the companion programs, silently and with a prompt left waiting, until the person
# has approved the app. 0x40 in the first field of the mark on the app means they have.
approved() {
    [ "$system" = macos ] || return 0
    mark=$(xattr -p com.apple.quarantine "$app" 2>/dev/null) || return 0
    [ $((0x${mark%%;*} & 0x40)) != 0 ]
}

# Run pressure-runtime with the arguments after FILE, its answer in FILE. 124 is a timeout.
run_setup() {
    out=$1
    shift
    "$bin/pressure-runtime" "$@" >"$out" 2>/dev/null </dev/null &
    child=$!
    waited=0
    while kill -0 "$child" 2>/dev/null; do
        if [ "$waited" -ge 60 ]; then
            kill "$child" 2>/dev/null
            wait "$child" 2>/dev/null
            return 124
        fi
        sleep 1
        waited=$((waited + 1))
    done
    wait "$child"
}

setup_check() {
    if ! has_setup; then
        say "This version has no setup check. It comes with Beta 5."
    elif [ "$system" = macos ]; then
        say "After you have opened Pressure One once, check the setup with:"
        say "  \"$bin/pressure-runtime\" setup check"
    else
        run_setup "$root/setup-output" setup check
        [ $? != 124 ] || say "The setup check took too long and was stopped."
        [ "$quiet" = 1 ] || cat "$root/setup-output"
        rm -f "$root/setup-output"
    fi
}

first_launch() {
    [ "$system" = macos ] || return 0
    cat <<EOF

The first time you open it
  This beta is not notarized by Apple, so macOS stops it until you approve it. That is expected.
  1. Open Pressure One from $(dirname "$app"). macOS says it cannot check the app. Close that
     message. Do not move the app to the Trash.
  2. Within about an hour, open System Settings, then Privacy & Security. Scroll down to Security.
     Choose Open beside the note about Pressure One, then Open Anyway.
  3. Enter your login password when asked.
  The download matched the SHA-256 published with the release. If you would rather not go on, run
  this script again with --uninstall.
EOF
}

open_app() {
    if [ "$system" = macos ]; then
        open "$app"
    elif [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        problem "There is no desktop session here, so Pressure One was not opened."
    else
        nohup "$bin/Pressure" >/dev/null 2>&1 </dev/null &
    fi
}

install_skill() {
    case "$1" in
        claude) set -- "$HOME/.claude/skills" ;;
        codex) set -- "$HOME/.agents/skills" ;;
        all) set -- "$HOME/.claude/skills" "$HOME/.agents/skills" ;;
        *) die "Choose --skill claude, codex or all." ;;
    esac
    if [ "$dry" = 1 ]; then
        for base; do result "Would write the pressure-one-setup skill to $base"; done
        return 0
    fi
    temp=$(mktemp -d) || die "Cannot make a temporary folder."
    mkdir "$temp/references" "$temp/agents"
    for file in SKILL.md references/troubleshooting.md agents/openai.yaml; do
        fetch "$RAW/$file" "$temp/$file" || {
            rm -rf "$temp"
            die "Could not download the skill. Nothing was changed."
        }
    done
    grep -q '^name: pressure-one-setup$' "$temp/SKILL.md" || {
        rm -rf "$temp"
        die "The skill download is not what was expected. Nothing was changed."
    }
    for base; do
        mkdir -p "$base/pressure-one-setup" && cp -R "$temp/." "$base/pressure-one-setup/" || die "Cannot write to $base."
        result "Installed the pressure-one-setup skill in $base. Start a new session to use it."
    done
    rm -rf "$temp"
}

uninstall() {
    [ -d "$root/current" ] || {
        result "Pressure One was not installed by this script here. Nothing to remove."
        return 0
    }
    stop_if_running
    # setup undo covers the whole account, so another copy's connections would go too.
    if [ -z "$agents" ] && has_setup && other=$(another_copy); then
        needs_you "Another copy of Pressure One is at $other
Removing this one can also remove the agent connections setup made for that copy. Nothing was changed.
Run this again with one of these:
  --uninstall --agents remove   remove the connections too
  --uninstall --agents keep     leave the connections alone"
    fi
    if [ "$dry" = 1 ]; then
        result "Would remove $app, the version kept for rollback and the menu entry. Projects and settings stay."
        [ "$agents" = keep ] || ! has_setup || result "Would first remove the Claude Code and Codex connections that setup added."
        return 0
    fi
    lock
    by_hand=1
    left=''
    if [ "$agents" != keep ] && has_setup && approved; then
        run_setup "$root/setup-output" setup undo --json
        code=$?
        left=$(tr '{' '\n' <"$root/setup-output" | grep '"state": *"changed"' | sed -n 's/.*"id": *"\([^"]*\)".*/\1/p' | tr '\n' ' ')
        rm -f "$root/setup-output"
        case "$code" in
            0 | 2) by_hand=0 ;;
            *) die "Could not remove the agent connections that setup added. Nothing was removed.
Close Claude Code and Codex and try again, or leave the connections alone with --uninstall --agents keep" ;;
        esac
    fi
    [ "$system" = macos ] || desktop_entry remove
    remove_listed "$app" "$root/current/files"
    remove_listed "$root/previous/app" "$root/previous/files"
    [ -d "$app" ] && [ "$system" = linux ] || rm -rf "$root/current"
    [ -d "$root/previous/app" ] || rm -rf "$root/previous"
    result "Removed Pressure One. Your projects, settings, saved keys and stem model are still here."
    if [ "$by_hand" = 1 ]; then
        say "If you connected an agent, remove the entries too:"
        say "  claude mcp remove pressure_live; claude mcp remove pressure"
        say "  codex mcp remove pressure_live; codex mcp remove pressure"
    elif [ -n "$left" ]; then
        result "These agent connections were changed after setup, so they were left: $left"
    else
        say "Removed the agent connections that setup added."
    fi
}

# Another copy in a usual place, or the one the application menu opens.
another_copy() {
    if [ "$system" = macos ]; then
        set -- "/Applications/Pressure One.app" "$HOME/Applications/Pressure One.app"
    else
        entry="${XDG_DATA_HOME:-$HOME/.local/share}/applications/pressure-one.desktop"
        set -- /usr/lib/pressure-one "${XDG_DATA_HOME:-$HOME/.local/share}/pressure-one/app" \
            "$(sed -n 's|^Exec="\{0,1\}\(/.*\)/Pressure"\{0,1\}\( .*\)\{0,1\}$|\1|p' "$entry" 2>/dev/null | head -n 1)"
    fi
    for copy; do
        [ -n "$copy" ] && [ -d "$copy" ] || continue
        [ "$(cd "$copy" && pwd -P)" != "$(cd "$app" 2>/dev/null && pwd -P)" ] || continue
        printf '%s\n' "$copy"
        return 0
    done
    return 1
}

rollback() {
    [ -d "$root/previous/app" ] || die "There is no earlier version to go back to."
    stop_if_running
    old=$(meta previous version)
    if [ "$dry" = 1 ]; then
        result "Would go back from $(meta current version) to $old."
        return 0
    fi
    lock
    mkdir "$root/next" && cp "$root/previous/version" "$root/previous/sha256" "$root/previous/files" \
        "$root/previous/programs" "$root/next/" && swap "$root/previous/app" ||
        die "Could not go back. The installed version is unchanged."
    result "Pressure One $old is back. Projects saved by the newer version may not open in it."
}

# Unpack $1 into staging and describe it in next/. Everything that can fail happens before swap.
unpack() {
    mkdir "$root/staging/files" || return 1
    if [ "$system" = macos ]; then
        inside="Pressure One.app"
        names=$(unzip -Z1 "$1") || return 1
    else
        inside=Pressure-One-Linux-x86_64
        names=$(tar -tzf "$1") || return 1
        # Files and folders only. A link could point out of the folder.
        if tar -tvzf "$1" | grep -qv '^[-d]'; then return 1; fi
    fi
    if printf '%s\n' "$names" | awk -v top="$inside" '
        {n = split($0, p, "/"); for (i = 1; i <= n; i++) if (p[i] == "..") bad = 1; if (p[1] != top) bad = 1}
        END {exit !bad}'; then return 1; fi
    if [ "$system" = macos ]; then
        ditto -x -k "$1" "$root/staging/files" || return 1
    else
        tar -xzf "$1" -C "$root/staging/files" --no-same-owner || return 1
    fi
    staged="$root/staging/files/$inside"
    staged_bin=$staged
    if [ "$system" = macos ]; then
        staged_bin="$staged/Contents/MacOS"
        codesign --verify --deep --strict "$staged" || return 1
        # What a browser writes, so Gatekeeper checks the app at first launch. 0x0100 is what Finder
        # sets when a person puts an app in its place: it runs from there, not from a random copy.
        xattr -r -w com.apple.quarantine "0181;$(printf %x "$(date +%s)");Pressure One installer;" "$staged" || return 1
    fi
    mkdir "$root/next" || return 1
    for name in $PROGRAMS; do
        [ -s "$staged_bin/$name" ] && [ -x "$staged_bin/$name" ] || return 1
        printf '%s %s\n' "$(digest "$staged_bin/$name")" "$name" >>"$root/next/programs" || return 1
    done
    list_files "$staged" >"$root/next/files" && printf '%s\n' "$2" >"$root/next/version" &&
        printf '%s\n' "$3" >"$root/next/sha256"
}

install_app() {
    if [ -n "$archive" ]; then
        [ -f "$archive" ] || die "Cannot find $archive"
        [ -n "$checksums" ] || checksums="$(dirname "$archive")/SHA256SUMS"
        [ -f "$checksums" ] || die "Cannot find $checksums. Use --checksums to say where it is."
        [ -n "$version" ] || version=local
        size=$(wc -c <"$archive" | tr -d ' ')
    elif [ -z "$version" ]; then
        say "Looking for the newest release…"
        list=$(mktemp) || die "Cannot make a temporary file."
        fetch "$API" "$list" || {
            rm -f "$list"
            die "Could not reach GitHub. Nothing was changed. Check your connection and try again."
        }
        version=$(newest "$list")
        rm -f "$list"
        [ -n "$version" ] || die "GitHub lists no release with $asset. Nothing was changed."
    fi

    installed=$(meta current version)
    if [ -z "$archive" ] && [ -n "$installed" ]; then
        if [ "$pinned" = 0 ] && is_older "$version" "$installed"; then
            result "Pressure One $installed is installed, which is newer than $version. Nothing changed."
            return 0
        fi
        if [ "$installed" = "$version" ] && intact; then
            result "Pressure One $version is already installed in $app. Nothing changed."
            [ "$dry" = 1 ] || [ "$system" = macos ] || missing=$(missing_libraries)
            return 0
        fi
    fi
    if [ -e "$app" ] && [ -z "$installed" ] && [ ! -d "$root/aside" ] && [ ! -d "$root/next" ]; then
        die "There is already something this script did not install at $app. Move it away, or choose another folder with --dir."
    fi
    stop_if_running

    if [ -z "$archive" ]; then
        size=$(remote_size "$FILES/pressure-one-v$version/$asset")
        [ -n "$size" ] || die "Could not find $asset in release $version, or GitHub is out of reach. Nothing was changed."
    fi
    check_space "$size"
    if [ "$dry" = 1 ]; then
        result "Would install Pressure One $version ($((size / 1000000)) MB download) in $app."
        [ -z "$installed" ] || result "Would keep $installed for --rollback."
        return 0
    fi

    lock
    mkdir "$root/staging" || die "Cannot write to $root. Nothing was changed."
    if [ -z "$archive" ]; then
        archive="$root/staging/$asset"
        checksums="$root/staging/SHA256SUMS"
        say "Downloading Pressure One $version, $((size / 1000000)) MB…"
        fetch "$FILES/pressure-one-v$version/SHA256SUMS" "$checksums" &&
            fetch "$FILES/pressure-one-v$version/$asset" "$archive" ||
            die "The download did not finish. Nothing was changed."
    fi
    want=$(tr -d '\r' <"$checksums" | awk -v name="$asset" '{sub(/^\*/, "", $2)} $2 == name && length($1) == 64 {print tolower($1)}')
    got=$(digest "$archive")
    [ -n "$want" ] || die "SHA256SUMS has no entry for $asset. Nothing was changed."
    [ "$got" = "$want" ] || die "The download does not match its published SHA-256. Nothing was changed.
  expected $want
  received $got
Try again later. If it happens twice, report it: https://github.com/$REPO/issues"
    say "The SHA-256 matches the one published with the release."
    if [ "$installed" = "$version" ] && [ "$got" = "$(meta current sha256)" ] && intact; then
        result "Pressure One $version is already installed in $app. Nothing changed."
        return 0
    fi

    unpack "$archive" "$version" "$got" || {
        rm -rf "$root/next"
        die "Could not unpack the release. The disk may be full or the archive damaged. Nothing was changed."
    }
    if [ "$system" = linux ] && LC_ALL=C ldd "$staged/Pressure" 2>&1 | grep -q 'GLIBC_.*not found'; then
        rm -rf "$root/next"
        die "This Linux system is older than the build needs (glibc 2.39, as in Ubuntu 24.04). Nothing was changed."
    fi
    stop_if_running
    mkdir -p "$(dirname "$app")" && swap "$staged" || {
        rm -rf "$root/next"
        die "Could not put the new version in place. The installed version is unchanged."
    }
    result "Installed Pressure One $version in $app"
    [ -z "$installed" ] || say "Kept $installed. Go back to it with --rollback."
    if [ "$system" = linux ]; then
        desktop_entry add
        missing=$(missing_libraries)
    fi
    [ -n "$missing" ] || setup_check
    [ "$quiet" = 1 ] || first_launch
}

main() {
    version='' dir='' archive='' checksums='' skill='' agents='' action=install
    launch=0 dry=0 quiet=0 pinned=0 locked=0 missing=''
    while [ $# -gt 0 ]; do
        case "$1" in
            --version | --dir | --archive | --checksums | --skill | --agents)
                [ $# -ge 2 ] && [ -n "$2" ] || die "$1 needs a value."
                case "$1" in
                    --version) version=${2#pressure-one-v} pinned=1 ;;
                    --dir) dir=$2 ;;
                    --archive) archive=$2 ;;
                    --checksums) checksums=$2 ;;
                    --skill) skill=$2 action=skill ;;
                    --agents) agents=$2 ;;
                esac
                shift
                ;;
            --launch) launch=1 ;;
            --dry-run) dry=1 ;;
            --quiet) quiet=1 ;;
            --rollback) action=rollback ;;
            --uninstall) action=uninstall ;;
            --help | -h) usage; exit 0 ;;
            *) usage >&2; die "Unknown option: $1" ;;
        esac
        shift
    done
    case "$agents" in '' | remove | keep) ;; *) die "Choose --agents remove or keep." ;; esac
    case "$version" in *[!0-9A-Za-z.-]*) die "That is not a version: $version" ;; esac

    protocols='=https'
    # For the tests only, and only on this computer.
    case "${PRESSURE_ONE_TEST_FEED:-}" in
        http://127.0.0.1:*)
            protocols='=http'
            API="$PRESSURE_ONE_TEST_FEED/releases.json"
            FILES="$PRESSURE_ONE_TEST_FEED/download"
            RAW="$PRESSURE_ONE_TEST_FEED/skill"
            ;;
    esac
    [ -n "${HOME:-}" ] || die "HOME is not set."
    if [ "$action" = skill ]; then
        install_skill "$skill"
        exit 0
    fi
    [ -z "${SUDO_USER:-}" ] || die "Run this without sudo. It installs for you alone and needs no administrator rights."

    case "$(uname -s)" in
        Darwin)
            system=macos asset=Pressure-One-macOS-universal.zip
            major=$(sw_vers -productVersion | cut -d. -f1)
            [ "$major" -ge 13 ] || die "Pressure One needs macOS 13 or later."
            ;;
        Linux)
            system=linux asset=Pressure-One-Linux-x86_64.tar.gz
            [ "$(uname -m)" = x86_64 ] || die "Pressure One for Linux needs an x86_64 computer. This one is $(uname -m)."
            ;;
        *) die "This script is for macOS and Linux. On Windows use install.ps1." ;;
    esac
    if [ -n "$dir" ]; then
        case "$dir" in /*) ;; *) dir="$PWD/$dir" ;; esac
        [ "$dir" = / ] || dir=${dir%/}
    fi
    if [ "$system" = macos ]; then
        app="${dir:-$HOME/Applications}/Pressure One.app"
        root="$HOME/Library/Application Support/Pressure One Installer"
        # Beside the app, so putting it in place stays a rename on one disk.
        [ -z "$dir" ] || root="$dir/.pressure-one-installer"
        bin="$app/Contents/MacOS"
    else
        root="${dir:-${XDG_DATA_HOME:-$HOME/.local/share}/pressure-one}"
        # These would need escaping in the menu entry.
        case "$root" in *[\"\\\`\$%]*) die "Choose a folder without quotes, backslashes, dollar or percent signs." ;; esac
        # The running editor is found by its real path.
        rest=''
        while [ ! -d "$root" ]; do
            rest="/$(basename "$root")$rest"
            root=$(dirname "$root")
        done
        root=$(cd "$root" && pwd -P)$rest
        app="$root/app"
        bin=$app
    fi

    trap finish EXIT
    trap 'exit 1' HUP INT TERM
    if [ "$dry" = 0 ] && { [ -d "$root/aside" ] || [ -d "$root/next" ]; }; then lock; fi
    case "$action" in
        install) install_app ;;
        rollback) rollback ;;
        uninstall) uninstall; exit 0 ;;
    esac
    if [ -n "$missing" ]; then
        needs_you "
ONE MORE STEP: Pressure One will not start until this computer has some missing libraries.
On Ubuntu, copy this line and run it. Other systems name the packages differently.

  sudo apt install ${missing% }
"
    fi
    if [ "$launch" = 1 ] && [ "$dry" = 0 ]; then open_app; fi
}

main "$@"
