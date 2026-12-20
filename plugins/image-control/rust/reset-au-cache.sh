#!/bin/bash
# Clears stale Audio Unit registration caches during ImageControl RS AU development on macOS.
set -eo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/image-control/rust/common.sh
source "$SCRIPT_DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Clear the macOS, GarageBand, and Logic Audio Unit caches, remove ImageControl RS from REAPER's AU cache,
and restart AudioComponentRegistrar.
Hosts rescan every Audio Unit on their next launch. Quit hosts first.
Run this only when a host or auval keeps a stale ImageControl RS registration. Builds and tests never run it.

OPTIONS:
    -h | --help
        Display these instructions without changing anything.

    -n | --dry-run
        Print what would be removed without changing anything.
"

# Parses the options before removing any cache.
parse_arguments() {
    DRY_RUN=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                printf '%s\n' "$USAGE"
                exit 0
                ;;
            -n | --dry-run) DRY_RUN=true ;;
            *) print_error_and_exit "Unknown option: $1. See --help." ;;
        esac
        shift
    done
}

# Removes one cache file or directory when it exists.
remove_cache() {
    local path="$1"
    [ -e "$path" ] || return 0
    if [ "$DRY_RUN" = true ]; then
        echo "Would remove: $path"
    else
        rm -rf "$path"
        echo "Removed: $path"
    fi
}

# Removes only ImageControl RS lines from a REAPER AU cache, so REAPER rescans this plugin without forgetting others.
clean_reaper_cache() {
    local cache="$1" temporary
    [ -f "$cache" ] || return 0
    grep -q "ImageControl RS" "$cache" || return 0
    if [ "$DRY_RUN" = true ]; then
        echo "Would remove ImageControl RS entries from: $cache"
        return
    fi
    temporary=$(mktemp "${cache}.XXXXXX")
    grep -v "ImageControl RS" "$cache" > "$temporary" || true
    mv "$temporary" "$cache"
    echo "Cleaned: $cache"
}

# Removes the Audio Unit caches of the system and the Apple hosts.
reset_caches() {
    parse_arguments "$@"
    [ "$BASH_PLATFORM" = mac ] || print_error_and_exit "Audio Unit caches exist only on macOS."
    local cache
    for cache in \
        "$HOME/Library/Caches/AudioUnitCache" \
        "$HOME/Library/Caches/com.apple.logic10/AudioUnitCache" \
        "$HOME/Library/Containers/com.apple.logic10/Data/Library/Caches/AudioUnitCache" \
        "$HOME/Library/Containers/com.apple.logicpro10/Data/Library/Caches/AudioUnitCache" \
        "$HOME/Library/Containers/com.apple.garageband10/Data/Library/Caches/AudioUnitCache" \
        "$HOME/Library/Preferences/com.apple.audio.InfoHelper.plist" \
        "$HOME/Library/Preferences/com.apple.audio.SandboxHelper.plist"; do
        remove_cache "$cache"
    done
    for cache in "$HOME/Library/Application Support/REAPER"/reaper-auplugins*.ini; do
        clean_reaper_cache "$cache"
    done
    if [ "$DRY_RUN" = true ]; then
        echo "Would restart AudioComponentRegistrar"
    else
        killall -q AudioComponentRegistrar || true
        echo "Restarted AudioComponentRegistrar"
    fi
}

reset_caches "$@"
