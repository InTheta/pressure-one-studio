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
  --dir FOLDER      install in this new or empty folder instead of the usual one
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

meta() { cat "$state/$1/$2" 2>/dev/null; }

# Whether file $1 records the five programs, each once.
# shellcheck disable=SC2086 # PROGRAMS is a list
names_ok() {
    ! grep -Eqv '^[0-9a-f]{64} [A-Za-z-]+$' "$1" &&
        [ "$(awk '{print $2}' "$1" | LC_ALL=C sort | tr '\n' ' ')" = "$(printf '%s\n' $PROGRAMS | LC_ALL=C sort | tr '\n' ' ')" ]
}

# Whether the programs in folder $1 are the ones recorded in file $2.
matches() {
    [ -f "$2" ] && names_ok "$2" || return 1
    while read -r sum name; do
        [ -f "$1/$name" ] && [ -x "$1/$name" ] && [ "$(digest "$1/$name")" = "$sum" ] || return 1
    done <"$2"
}

intact() { matches "$bin" "$state/current/programs"; }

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
        # Step into each folder, make sure it is the one meant, and delete from inside it. A folder that
        # is swapped for a link afterwards is not followed, because this stays in the one it entered.
        (
            base=$(cd "$1" && pwd -P) && cd "$base" || exit 1
            last='' there=1
            while IFS= read -r name; do
                case "/$name/" in */../*) continue ;; esac
                folder=''
                case "$name" in */*) folder="/${name%/*}" ;; esac
                if [ "$folder" != "$last" ]; then
                    last=$folder there=0
                    [ -d "$base$folder" ] || continue
                    cd "$base$folder" 2>/dev/null && [ "$(pwd -P)" = "$base$folder" ] || exit 1
                    there=1
                fi
                [ "$there" = 0 ] || rm -f "./${name##*/}"
            done <"$2"
        ) || die "Stopped: a folder in $1 was replaced by a link or became unreadable while its files were being removed.
Nothing outside Pressure One was touched. Put the folder back and run this again."
    fi
    find "$1" -depth -type d -empty -delete 2>/dev/null
    [ ! -d "$1" ] || problem "Left files that are not part of Pressure One in: $1"
}

list_files() { (cd "$1" && find . ! -type d | sed 's|^\./||' | LC_ALL=C sort); }

# Put record $1, a folder with the four files that describe a version, out of the way. It goes with
# this run's scratch folder. One with anything else in it is kept.
drop_record() {
    [ -d "$1" ] || return 0
    if [ "$(list_files "$1" | tr '\n' ' ')" = "files programs sha256 version " ]; then
        mv "$1" "$(mktemp -d "$scratch/record-XXXXXX")/"
    else
        mv "$1" "$(mktemp -d "$state/kept-XXXXXX")/"
    fi
}

# Put the unpacked app $1 in place, described by the record $2. The record goes to $state/next and
# the old version to $state/aside, each in one rename, so recover() can finish or undo the rest if
# this is cut off. Returns 1 when nothing changed, 3 when it stopped partway.
swap() {
    if [ -e "$app" ]; then
        mkdir "$scratch/aside" && cp "$state/current/version" "$state/current/sha256" "$state/current/files" \
            "$state/current/programs" "$scratch/aside/" || return 1
    fi
    mv "$2" "$state/next" || return 1
    if [ -e "$app" ] && { ! mv "$scratch/aside" "$state/aside" || ! mv "$app" "$state/aside/app"; }; then
        drop_record "$state/aside"
        drop_record "$state/next"
        return 1
    fi
    if ! mv "$1" "$app"; then
        if [ -d "$state/aside/app" ]; then mv "$state/aside/app" "$app" || return 3; fi
        drop_record "$state/aside"
        drop_record "$state/next"
        return 1
    fi
    settle || return 3
}

settle() {
    if [ -d "$state/next" ]; then
        drop_record "$state/current"
        mv "$state/next" "$state/current" || return 1
    fi
    [ -d "$state/aside" ] || return 0
    if [ "$system" = linux ]; then
        # Something the person saved in the app's folder stays with the app.
        list_files "$state/aside/app" >"$scratch/there" && LC_ALL=C comm -23 "$scratch/there" "$state/aside/files" >"$scratch/mine" || return 1
        while IFS= read -r name; do
            [ ! -e "$app/$name" ] || continue
            mkdir -p "$(dirname "$app/$name")" && mv "$state/aside/app/$name" "$app/$name" || return 1
        done <"$scratch/mine"
    fi
    remove_listed "$state/previous/app" "$state/previous/files"
    drop_record "$state/previous" || return 1
    mv "$state/aside" "$state/previous"
}

# An earlier run was cut off: finish it when the new app is in place, or put the old one back.
recover() {
    if [ -d "$state/aside" ]; then
        if [ -e "$app" ] && [ -d "$state/aside/app" ]; then
            settle || partway
        elif [ -d "$state/aside/app" ]; then
            mv "$state/aside/app" "$app" || partway
            drop_record "$state/aside"
            drop_record "$state/next"
        else
            drop_record "$state/aside"
            drop_record "$state/next"
        fi
        say "Finished or undid an install that was interrupted earlier."
    elif [ -d "$state/next" ]; then
        if [ -e "$app" ] && [ ! -d "$state/current" ]; then settle || partway; else drop_record "$state/next"; fi
    fi
}

partway() {
    die "This stopped partway. Both versions are still on the disk, in $app and $state.
Free some disk space if it is full, then run this again to finish or undo it."
}

# Whether folder $1 is a complete record: four plain files, the five programs with their hashes, and
# a list that names nothing outside the app.
record_ok() {
    for item in version sha256 files programs; do [ -f "$1/$item" ] && [ -s "$1/$item" ] || return 1; done
    grep -Eqx '[0-9A-Za-z.-]+' "$1/version" && grep -Eqx '[0-9a-f]{64}' "$1/sha256" || return 1
    names_ok "$1/programs" || return 1
    ! grep -Eq '^/|^$|(^|/)\.\.?(/|$)' "$1/files"
}

# Ownership is the marker together with records that fit it. The marker holds where the folder is
# and an ID that this script's other names carry. Returns 0 for ours, 1 for not ours, and 2 when
# there is a marker but the rest does not fit: then nobody knows, and nothing may be changed.
ownership() {
    id=''
    [ -f "$state/owner" ] && grep -Fxq 'Pressure One installer 2' "$state/owner" || return 1
    id=$(sed -n 's/^id //p' "$state/owner")
    printf '%s\n' "$id" | grep -Eqx '[0-9a-f]{32}' || return 2
    records=0
    for item in current next aside previous; do
        [ -e "$state/$item" ] || continue
        record_ok "$state/$item" || return 2
        [ "$item" = previous ] || records=1
    done
    [ "$records" = 0 ] || return 0
    # No version is recorded, as after a first install that was cut off. Then there may be nothing
    # here but this script's own working folders.
    [ ! -e "$app" ] || return 2
    [ "$root" = "$state" ] || ! has_files "$root" || return 2
    for item in "$state"/* "$state"/.[!.]* "$state"/..?*; do
        [ -e "$item" ] || continue
        case "$item" in
            "$state/owner" | "$state/try-$id-"*) ;;
            "$state/lock-"*) [ "$(cat "$item/id" 2>/dev/null)" = "$id" ] || return 2 ;;
            *) return 2 ;;
        esac
    done
}

owned() { [ "$own" = 0 ]; }

# The real path of a file or folder whose parent exists.
real() { printf '%s/%s\n' "$(cd "$(dirname "$1")" 2>/dev/null && pwd -P)" "$(basename "$1")"; }

link_found() {
    die "Found a link, or a folder that is no longer where it was installed: $1
Following it could change files that are not part of Pressure One. Nothing was changed.
Put the real folder back, or remove the link yourself, then run this again."
}

# Runs before anything is moved or deleted. Nothing this script owns may be a link, at any depth,
# and the folder must still really be where it was installed. find does not follow links.
check_place() {
    for item in "$asked" "$root" "$state" "$app" "$state/owner"; do
        [ ! -L "$item" ] || link_found "$item"
    done
    # Every link in the folder first, so nothing below reads through one.
    if [ -f "$state/owner" ] && grep -q '^Pressure One installer' "$state/owner"; then
        link=$(find "$state" -type l 2>/dev/null | head -n 1)
        [ -z "$link" ] || link_found "$link"
    fi
    own=0
    ownership || own=$?
    [ "$own" != 2 ] || die "Cannot tell whether $(dirname "$app") holds a Pressure One install. Its records are incomplete or do not fit together.
Nothing was changed. Choose a new or empty folder with --dir. If you are sure nothing in there is yours, delete it yourself:
  $state"
    owned || return 0
    grep -Fxq -e "path $(real "$state")" "$state/owner" || link_found "$state"
    if [ -e "$app" ]; then grep -Fxq -e "app $(real "$app")" "$state/owner" || link_found "$app"; fi
    for item in "$root" "$state" "$app"; do
        [ -d "$item" ] || continue
        link=$(find "$item" -type l 2>/dev/null | head -n 1)
        [ -z "$link" ] || link_found "$link"
    done
}

# Whether folder $1 has anything in it besides the installer's own folder.
has_files() {
    for item in "$1"/* "$1"/.[!.]* "$1"/..?*; do
        [ -e "$item" ] || [ -L "$item" ] || continue
        [ "$item" = "$state" ] || return 0
    done
    return 1
}

# A folder that is not ours yet must be new or empty, so no file of the person's can be in the way.
check_folder() {
    ! owned || return 0
    if [ -L "$state" ] || { [ -e "$root" ] && [ ! -d "$root" ]; } ||
        has_files "$root" || has_files "$state" || [ -e "$app" ] || [ -L "$app" ]; then
        die "There is already something this script did not install in $(dirname "$app"). Nothing was changed.
Choose a new or empty folder with --dir, or move what is there away."
    fi
}

# shellcheck disable=SC2329 # called by trap
finish() {
    code=$?
    trap - EXIT
    # Only what this run made, and not through a link that appeared while it ran.
    if [ -n "$mine" ] && [ ! -L "$state" ] && [ ! -L "$root" ] && grep -Fxq -e "path $(real "$state")" "$state/owner"; then
        [ -z "$scratch" ] || rm -rf "$scratch"
        rm -f "$mine/id"
        rmdir "$mine" 2>/dev/null
        # Nothing installed any more: the mark goes, and the folders if they are empty. Only leftovers
        # of earlier runs keep the mark, so the next run still knows them.
        if [ ! -e "$state/current" ] && [ ! -e "$state/next" ] && [ ! -e "$state/aside" ]; then
            own=0
            ownership || own=$?
            if [ "$own" != 0 ] || [ "$(ls -A "$state")" = owner ]; then
                made=$(grep -Fx 'made the folder' "$state/owner")
                rm -f "$state/owner"
                rmdir "$state" 2>/dev/null
                [ -z "$made" ] || rmdir "$root" 2>/dev/null
            fi
        fi
    fi
    exit "$code"
}

lock() {
    [ -z "$mine" ] || return 0
    check_folder
    if ! owned; then
        made=''
        [ -d "$root" ] || made='made the folder'
        mkdir -p "$state" "$(dirname "$app")" || die "Cannot write to $root. Choose another folder with --dir."
        id=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
        if ! printf '%s\n' 'Pressure One installer 2' "id $id" "path $(real "$state")" "app $(real "$app")" "$made" >"$state/owner"; then
            rm -f "$state/owner"
            rmdir "$state" 2>/dev/null
            die "Cannot write to $root."
        fi
    fi
    # Each run has a lock of its own and removes only that one. Two at once both see the other.
    mkdir "$state/lock-$$" || die "Cannot write to $root. Nothing was changed."
    mine="$state/lock-$$"
    printf '%s\n' "$id" >"$mine/id" || die "Cannot write to $root. Nothing was changed."
    for other in "$state"/lock-*; do
        [ "$other" != "$mine" ] && [ "$(cat "$other/id" 2>/dev/null)" = "$id" ] || continue
        kill -0 "${other##*-}" 2>/dev/null || continue
        needs_you "Another install is running. If it is not, delete this folder and try again: $other"
    done
    for litter in "$state/try-$id-"*; do
        [ ! -d "$litter" ] || say "An earlier run was cut off and left this folder. You can delete it: $litter"
    done
    scratch=$(mktemp -d "$state/try-$id-XXXXXX") || die "Cannot write to $root. Nothing was changed."
    recover
}

desktop_entry() {
    entry="${XDG_DATA_HOME:-$HOME/.local/share}/applications/pressure-one.desktop"
    if [ -L "$entry" ]; then
        say "Left the application menu entry alone, because it is a link: $entry"
        return 0
    fi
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
        run_setup "$scratch/setup-output" setup check
        [ $? != 124 ] || say "The setup check took too long and was stopped."
        [ "$quiet" = 1 ] || cat "$scratch/setup-output"
        rm -f "$scratch/setup-output"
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

SKILL_FILES="SKILL.md references/troubleshooting.md agents/openai.yaml scripts/setup_mcp.py"
# The skill this script belongs to. test_install.py checks that these match the files in the repository.
SKILL_SUMS="30d0d8c3a70830b6135c26747103f297feecb2bdfe6358bd3ac0033b86353372  SKILL.md
d774a804273f4e466dc18884d32c23e8c4ae54b61b23d86e98cd0fa185ccd511  references/troubleshooting.md
2271227736110fca1edafa516ecd5ea60c45fc52aa8f5eca0bf7e694601b513c  agents/openai.yaml
51a2116d7b1914badfa53ae15b002e111ebac2199653788a11ddbacc424b3ce8  scripts/setup_mcp.py"

# Whether folder $1 holds only skill files this script wrote and nobody has changed. The record
# names each file with its SHA-256. Without a record it is someone else's copy, even an identical one.
skill_is_ours() {
    [ ! -L "$1" ] && [ -d "$1" ] && [ -z "$(find "$1" -type l | head -n 1)" ] && [ -f "$1/.installed" ] || return 1
    list_files "$1" | while IFS= read -r name; do
        [ "$name" != .installed ] || continue
        case " $SKILL_FILES " in *" $name "*) ;; *) echo other; break ;; esac
        grep -Fxq -e "$(digest "$1/$name")  $name" "$1/.installed" || { echo changed; break; }
    done | grep -q . && return 1
    return 0
}

# Put back what skill_swap moved, for every line "base<tab>work" in $temp/work.
skill_undo() {
    while IFS="$tab" read -r base work; do
        if [ -d "$work/old" ]; then
            [ ! -e "$base/pressure-one-setup" ] || mv "$base/pressure-one-setup" "$work/new"
            mv "$work/old" "$base/pressure-one-setup"
        elif [ ! -d "$work/new" ]; then
            mv "$base/pressure-one-setup" "$work/new"
        fi
    done <"$temp/work"
}

skill_cleanup() {
    while IFS="$tab" read -r base work; do
        # A copy that could not be put back is never deleted.
        if [ -d "$work/old" ] && [ "$1" = failed ]; then
            problem "Your earlier copy of the skill is in $work/old"
        else
            rm -rf "$work"
        fi
    done <"$temp/work"
    rm -rf "$temp"
}

install_skill() {
    tab=$(printf '\t')
    for folder in "${CLAUDE_CONFIG_DIR:-/}" "${CODEX_HOME:-/}"; do
        case "$folder" in /*) ;; *) die "CLAUDE_CONFIG_DIR and CODEX_HOME must be full paths. Nothing was changed." ;; esac
    done
    claude="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills"
    codex="$HOME/.agents/skills"
    [ -z "${CODEX_HOME:-}" ] || codex="$CODEX_HOME/skills"
    case "$1" in
        claude) set -- "$claude" ;;
        codex) set -- "$codex" ;;
        all) set -- "$claude" "$codex" ;;
        *) die "Choose --skill claude, codex or all." ;;
    esac
    if [ "$dry" = 1 ]; then
        for base; do result "Would write the pressure-one-setup skill to $base"; done
        return 0
    fi
    temp=$(mktemp -d) || die "Cannot make a temporary folder."
    : >"$temp/work"
    mkdir -p "$temp/set/references" "$temp/set/agents" "$temp/set/scripts"
    for file in $SKILL_FILES; do
        fetch "$RAW/$file" "$temp/set/$file" && [ -s "$temp/set/$file" ] || {
            rm -rf "$temp"
            die "Could not download the whole skill. Nothing was changed."
        }
    done
    for file in $SKILL_FILES; do printf '%s  %s\n' "$(digest "$temp/set/$file")" "$file"; done >"$temp/set/.installed"
    [ "$(cat "$temp/set/.installed")" = "$SKILL_SUMS" ] || {
        rm -rf "$temp"
        die "The skill files do not belong to this version of the script. They may have just been updated. Nothing was changed.
Get this script again in a few minutes and retry."
    }
    # Check every folder before touching any.
    for base; do
        place="$base/pressure-one-setup"
        if [ -e "$place" ] || [ -L "$place" ]; then
            skill_is_ours "$place" || {
                rm -rf "$temp"
                needs_you "The skill in $place was changed, or this script did not install it. Nothing was changed.
Move that folder somewhere else to keep your changes, then run this again."
            }
        fi
    done
    # Prepare complete copies beside their places, then swap them in by renaming.
    for base; do
        mkdir -p "$base" && work=$(mktemp -d "$base/.pressure-one-setup-XXXXXX") || {
            skill_cleanup failed
            die "Cannot write to $base. Nothing was changed."
        }
        printf '%s\t%s\n' "$base" "$work" >>"$temp/work"
        cp -R "$temp/set" "$work/new" || {
            skill_cleanup failed
            die "Cannot write to $base. Nothing was changed."
        }
    done
    while IFS="$tab" read -r base work; do
        place="$base/pressure-one-setup"
        if { [ ! -e "$place" ] || mv "$place" "$work/old"; } && mv "$work/new" "$place"; then continue; fi
        skill_undo
        skill_cleanup failed
        die "Could not put the skill in $base. The copies you had are back."
    done <"$temp/work"
    skill_cleanup finished
    for base; do result "Installed the pressure-one-setup skill in $base. Start a new session to use it."; done
}

# Read the answer of setup undo from file $1. Prints "changed ID" for an entry the person edited, which
# stays on purpose, and "open ID" for one of ours that is still there. Fails unless the whole answer is
# valid JSON in the one shape the worker prints: a flat object with a numeric schema 1 and a list of
# steps, each with an id and a state.
undo_answer() {
    text='"([^"\\[:cntrl:]]|\\(["\\/bfnrt]|u[0-9a-fA-F]{4}))*"'
    plain="($text|true|false|null|-?(0|[1-9][0-9]*)(\\.[0-9]+)?)"
    flat="\\{($text:$plain(,$text:$plain)*)?\\}"
    step="\\{$text:($plain|$flat)(,$text:($plain|$flat))*\\}"
    steps="\"steps\":\\[($step(,$step)*)?\\]"
    member="$text:$plain"
    [ "$(wc -l <"$1" | tr -d ' ')" -le 1 ] &&
        LC_ALL=C grep -Eqx "\\{($member,)*$steps(,$member)*\\}" "$1" &&
        LC_ALL=C grep -Eqx "\\{(($member|$steps),)*\"schema\":1(,($member|$steps))*\\}" "$1" || return 1
    # Only the steps, one on a line, each without its action.
    LC_ALL=C grep -Eo "$steps" "$1" | sed 's/^"steps":\[//' | LC_ALL=C grep -Eo "$step" |
        LC_ALL=C sed -E "s/$text:$flat,?//g" | awk '
        function value(name,    at) {
            if (!match($0, "[{,]\"" name "\":\"[^\"\\\\]*\"")) return ""
            at = substr($0, RSTART + length(name) + 5, RLENGTH - length(name) - 6)
            return at
        }
        {
            id = value("id"); state = value("state")
            if (id == "" || state == "") {bad = 1; next}
            # Removed or already gone, and never added by setup.
            if (state == "ready" || state == "skipped") next
            print (state == "changed" ? "changed " : "open ") id
        }
        END {exit bad}'
}

uninstall() {
    owned && [ -d "$state/current" ] || {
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
        run_setup "$scratch/setup-output" setup undo --json
        code=$?
        again="Close Claude Code and Codex and run this again. To remove Pressure One anyway and leave those
connections in place, use --uninstall --agents keep"
        answer=$(undo_answer "$scratch/setup-output") && [ "$code" -le 2 ] ||
            die "Could not tell whether the agent connections were removed. Pressure One is still installed.
$again"
        open=$(printf '%s\n' "$answer" | sed -n 's/^open //p' | tr '\n' ' ')
        left=$(printf '%s\n' "$answer" | sed -n 's/^changed //p' | tr '\n' ' ')
        if [ -n "$open" ] || [ "$code" = 1 ] || { [ "$code" = 2 ] && [ -z "$left" ]; }; then
            die "These agent connections could not be removed: ${open:-unknown}
Pressure One is still installed.
$again"
        fi
        by_hand=0
    fi
    check_place
    [ "$system" = macos ] || desktop_entry remove
    remove_listed "$app" "$state/current/files"
    remove_listed "$state/previous/app" "$state/previous/files"
    [ -d "$app" ] && [ "$system" = linux ] || drop_record "$state/current"
    [ -d "$state/previous/app" ] || drop_record "$state/previous"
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
    owned && [ -d "$state/previous/app" ] || die "There is no earlier version to go back to."
    stop_if_running
    kept="$state/previous/app"
    [ "$system" = linux ] || kept="$kept/Contents/MacOS"
    old=$(meta previous version)
    if [ -z "$old" ] || [ ! -s "$state/previous/files" ] || [ ! -s "$state/previous/sha256" ] ||
        ! matches "$kept" "$state/previous/programs"; then
        die "The earlier version is damaged or incomplete, so it was not put back. The installed version is unchanged.
Install the version you want with --version instead."
    fi
    if [ "$dry" = 1 ]; then
        result "Would go back from $(meta current version) to $old."
        return 0
    fi
    lock
    check_place
    mkdir "$scratch/next" && cp "$state/previous/version" "$state/previous/sha256" "$state/previous/files" \
        "$state/previous/programs" "$scratch/next/" ||
        die "Could not go back. The installed version is unchanged."
    swap "$state/previous/app" "$scratch/next"
    case $? in
        0) ;;
        3) partway ;;
        *) die "Could not go back. The installed version is unchanged." ;;
    esac
    result "Pressure One $old is back. Projects saved by the newer version may not open in it."
    programs_are
}

# The setup skill reads this line.
programs_are() { say "Programs are in: $bin"; }

# Unpack $1 into the scratch folder and describe it in its next/. Everything that can fail happens before swap.
unpack() {
    mkdir "$scratch/files" || return 1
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
        ditto -x -k "$1" "$scratch/files" || return 1
    else
        tar -xzf "$1" -C "$scratch/files" --no-same-owner || return 1
    fi
    staged="$scratch/files/$inside"
    staged_bin=$staged
    if [ "$system" = macos ]; then
        staged_bin="$staged/Contents/MacOS"
        codesign --verify --deep --strict "$staged" || return 1
        # What a browser writes, so Gatekeeper checks the app at first launch. 0x0100 is what Finder
        # sets when a person puts an app in its place: it runs from there, not from a random copy.
        xattr -r -w com.apple.quarantine "0181;$(printf %x "$(date +%s)");Pressure One installer;" "$staged" || return 1
    fi
    mkdir "$scratch/next" || return 1
    for name in $PROGRAMS; do
        [ -s "$staged_bin/$name" ] && [ -x "$staged_bin/$name" ] || return 1
        printf '%s %s\n' "$(digest "$staged_bin/$name")" "$name" >>"$scratch/next/programs" || return 1
    done
    list_files "$staged" >"$scratch/next/files" && printf '%s\n' "$2" >"$scratch/next/version" &&
        printf '%s\n' "$3" >"$scratch/next/sha256"
}

install_app() {
    check_folder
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
            programs_are
            return 0
        fi
    fi
    if [ -e "$app" ] && [ -z "$installed" ]; then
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
    if [ -z "$archive" ]; then
        archive="$scratch/$asset"
        checksums="$scratch/SHA256SUMS"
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
        programs_are
        return 0
    fi

    unpack "$archive" "$version" "$got" ||
        die "Could not unpack the release. The disk may be full or the archive damaged. Nothing was changed."
    if [ "$system" = linux ] && LC_ALL=C ldd "$staged/Pressure" 2>&1 | grep -q 'GLIBC_.*not found'; then
        die "This Linux system is older than the build needs (glibc 2.39, as in Ubuntu 24.04). Nothing was changed."
    fi
    stop_if_running
    check_place
    mkdir -p "$(dirname "$app")" && swap "$staged" "$scratch/next"
    case $? in
        0) ;;
        3) partway ;;
        *) die "Could not put the new version in place. The installed version is unchanged." ;;
    esac
    result "Installed Pressure One $version in $app"
    programs_are
    [ -z "$installed" ] || say "Kept $installed. Go back to it with --rollback."
    if [ "$system" = linux ]; then
        desktop_entry add
    fi
    [ -n "$missing" ] || setup_check
    [ "$quiet" = 1 ] || first_launch
}

main() {
    version='' dir='' archive='' checksums='' skill='' agents='' action=install
    launch=0 dry=0 quiet=0 pinned=0 mine='' own=1 id='' missing='' scratch=''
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
    [ -z "${SUDO_USER:-}" ] || die "Run this without sudo. It installs for you alone and needs no administrator rights."
    if [ "$action" = skill ]; then
        install_skill "$skill"
        exit 0
    fi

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
        state=$root
        asked=$root
    else
        root="${dir:-${XDG_DATA_HOME:-$HOME/.local/share}/pressure-one}"
        # These would need escaping in the menu entry.
        case "$root" in *[\"\\\`\$%]*) die "Choose a folder without quotes, backslashes, dollar or percent signs." ;; esac
        asked=$root
        # The running editor is found by its real path.
        rest=''
        while [ ! -d "$root" ]; do
            rest="/$(basename "$root")$rest"
            root=$(dirname "$root")
        done
        root=$(cd "$root" && pwd -P)$rest
        app="$root/app"
        bin=$app
        state="$root/.pressure-one-installer"
    fi

    trap finish EXIT
    trap 'exit 1' HUP INT TERM
    check_place
    # On every run, also when nothing has to be installed: without them the app cannot start.
    [ "$system" = macos ] || [ "$dry" = 1 ] || missing=$(missing_libraries)
    if [ "$dry" = 0 ] && owned && { [ -d "$state/aside" ] || [ -d "$state/next" ]; }; then lock; fi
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
