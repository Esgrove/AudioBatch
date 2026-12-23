#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/common.sh
source "$DIR/common.sh"

# Builds ImageControl and MS Control with xtask and installs their bundles into the user's plugin folders.
# Optionally validates the installed plugins with pluginval and, on macOS, auval.

USAGE="Usage: $0 [OPTIONS]

Install the ImageControl and MS Control VST3 plugins, and on macOS their Audio Units.
The plugins are built first with cargo xtask build, which builds Release into build/plugins-release/,
or build/plugins-vs-release/ with --visual-studio on Windows.

The VST3s are copied into the standard VST3 folder,
~/Library/Audio/Plug-Ins/VST3 on macOS and C:\\Program Files\\Common Files\\VST3 on Windows,
which triggers one UAC prompt when the folder is not writable.
On macOS, the Audio Units are copied into ~/Library/Audio/Plug-Ins/Components,
and the Audio Unit registry is restarted to pick up the new builds.
With --auv3, the Standalone container app that embeds the AUv3 is copied into ~/Applications
and its extension is registered with Launch Services and PlugInKit.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -r | --reuse
        Accepted for compatibility. The build always reuses the existing build directory.

    -c | --clean
        Delete the CMake build directory before rebuilding.
        Cannot be used with --reuse.

    -n | --ninja
        Use Ninja as the build system, which is the default on both platforms.

    -s | --visual-studio
        Use Visual Studio as the build system (Windows only, default is Ninja).

    -d | --debug
        Build and install the Debug build instead of Release.

    -V | --validate
        Validate the installed VST3s with pluginval, and on macOS also the Audio Units with auval.
        Use pluginval from PATH, or fetch and build the pinned version in ../.deps/ if missing.

    -L | --validation-level <5-10>
        Set pluginval strictness and enable validation. Default is 5.
        This level does not change auval's strict validation.

    -z | --notarize
        Sign with Developer ID, submit to Apple's notary service, and staple every plugin bundle (macOS only).
        Requires APPLE_TEAM_ID / CODESIGN_IDENTITY and notarization credentials in the environment.
        Cannot be used with --auv3.

    -a | --auv3
        Also build and install the AUv3 in its Standalone container app (macOS only).
        With --validate, auval also validates the AUv3 as aufx Egi3 Esgr.

    -v | --verbose
        Display commands being executed."

# Parses the install options and collects the options passed on to the build.
parse_arguments() {
    INSTALL_AUV3=false
    VALIDATE=false
    VALIDATION_LEVEL=5
    NOTARIZE=false
    BUILD_TYPE=Release
    USE_NINJA=true
    REUSE_BUILD_DIR=false
    BUILD_OPTIONS=(--scope plugins-cpp)

    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -r | --reuse)
                REUSE_BUILD_DIR=true
                ;;
            -c | --clean)
                BUILD_OPTIONS+=(--clean)
                ;;
            -n | --ninja)
                USE_NINJA=true
                ;;
            -s | --visual-studio)
                [ "$BASH_PLATFORM" = windows ] || print_error_and_exit "--visual-studio is only supported on Windows."
                USE_NINJA=false
                BUILD_OPTIONS+=(--generator visual-studio)
                ;;
            -d | --debug)
                BUILD_TYPE=Debug
                BUILD_OPTIONS+=(--debug)
                ;;
            -V | --validate)
                VALIDATE=true
                ;;
            -L | --validation-level)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for --validation-level."
                fi
                VALIDATION_LEVEL="$2"
                VALIDATE=true
                shift
                ;;
            -z | --notarize)
                NOTARIZE=true
                ;;
            -a | --auv3)
                INSTALL_AUV3=true
                BUILD_OPTIONS+=(--auv3)
                ;;
            -v | --verbose)
                set -x
                BUILD_OPTIONS+=(--verbose)
                ;;
            *)
                print_error "Unknown option: $1"
                print_usage_and_exit
                ;;
        esac
        shift
    done
    plugin_check_validation_level "$VALIDATION_LEVEL"
    if [ "$REUSE_BUILD_DIR" = true ] && [[ " ${BUILD_OPTIONS[*]} " == *" --clean "* ]]; then
        print_error_and_exit "--clean and --reuse cannot be used together."
    fi
    if [ "$NOTARIZE" = true ] && [ "$BASH_PLATFORM" != "mac" ]; then
        print_error_and_exit "--notarize is only supported on macOS."
    fi
    if [ "$INSTALL_AUV3" = true ] && [ "$BASH_PLATFORM" != "mac" ]; then
        print_error_and_exit "--auv3 is only supported on macOS."
    fi
    # The AUv3 container app is signed ad hoc with its sandbox entitlements, which Developer ID notarization would replace.
    if [ "$INSTALL_AUV3" = true ] && [ "$NOTARIZE" = true ]; then
        print_error_and_exit "--notarize cannot be used with --auv3."
    fi
}

# Copy and verify beside the destination, then publish by rename with a recoverable previous installation.
# Status 2 prevents an elevated retry from hiding a publication or recovery failure.
install_replacement() (
    local source="$1" destination="$2" verify_signature="${3:-false}"
    local directory transaction staged backup publishing=false
    directory=$(dirname "$destination") || exit 1
    mkdir -p "$directory" || exit 1
    transaction=$(mktemp -d "$directory/.plugin-install.XXXXXXXX") || exit 1
    staged="$transaction/${destination##*/}"
    backup="$transaction/previous"

    # Invoked by the EXIT trap, including explicit failures while errexit is disabled by the caller.
    # shellcheck disable=SC2329
    finish_replacement() {
        local status=$?
        trap - EXIT
        if [ "$status" -ne 0 ] && { [ -e "$backup" ] || [ -L "$backup" ]; }; then
            # Never delete the transaction if recovery fails. It holds the only intact previous copy.
            if ! rm -rf "$destination" || ! mv "$backup" "$destination"; then
                print_error "Recovery failed. Previous installation retained at $backup"
                exit 2
            fi
            status=2
        elif [ "$status" -ne 0 ] && [ "$publishing" = true ]; then
            if ! rm -rf "$destination"; then
                print_error "Failed to remove incomplete installation at $destination"
                exit 2
            fi
            status=2
        fi
        if ! rm -rf "$transaction"; then
            print_error "Failed to clean installation transaction at $transaction"
            exit 2
        fi
        exit "$status"
    }
    trap finish_replacement EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    cp -R "$source" "$staged" || exit 1
    diff -r "$source" "$staged" || exit 1
    if [ "$verify_signature" = true ]; then
        codesign --verify --deep --strict "$staged" || exit 1
    fi
    if [ -e "$destination" ] || [ -L "$destination" ]; then
        mv "$destination" "$backup" || exit 1
    fi
    publishing=true
    mv "$staged" "$destination" || exit 1
    diff -r "$source" "$destination" || exit 1
    if [ "$verify_signature" = true ]; then
        codesign --verify --deep --strict "$destination" || exit 1
    fi
)

# PowerShell single-quoted literals represent apostrophes by doubling them, not by shell escaping.
powershell_literal() {
    local value
    value=${1//\'/\'\'}
    printf "'%s'" "$value"
}

# Installs the VST3s that ELEVATED_SOURCES and ELEVATED_NAMES list in one elevated PowerShell, so one UAC prompt covers them.
# Each plugin is its own transaction, with native literal paths throughout,
# and keeps its backup if its rollback fails.
install_vst3_elevated() {
    print_yellow "Administrator rights are needed for $VST3_DIR, requesting elevation"
    local win_dir win_log log_file ps_body ps_command ps_encoded ps_plugins="" index
    win_dir=$(cygpath -w "$VST3_DIR")
    for index in "${!ELEVATED_SOURCES[@]}"; do
        ps_plugins+="@{ Source = $(powershell_literal "$(cygpath -w "${ELEVATED_SOURCES[$index]}")"); "
        ps_plugins+="Name = $(powershell_literal "${ELEVATED_NAMES[$index]}") }, "
    done
    # The elevated window closes on its own, so its errors are written to a log file and shown here.
    log_file=$(mktemp)
    win_log=$(cygpath -w "$log_file")
    read -r -d '' ps_body << 'POWERSHELL' || true
$ErrorActionPreference = 'Stop'
$failures = @()
[IO.Directory]::CreateDirectory($directory) | Out-Null
foreach ($plugin in $plugins) {
    $transaction = $null
    $backup = $null
    $failure = $null
    $keepBackup = $false
    $committed = $false
    $publishing = $false
    $destination = Join-Path $directory $plugin.Name
    try {
        $transaction = Join-Path $directory ('.plugin-install.' + [guid]::NewGuid().ToString('N'))
        [IO.Directory]::CreateDirectory($transaction) | Out-Null
        $staged = Join-Path $transaction $plugin.Name
        $backup = Join-Path $transaction 'previous'
        [IO.File]::Copy($plugin.Source, $staged)
        $expected = (Get-FileHash -LiteralPath $plugin.Source).Hash
        if ((Get-FileHash -LiteralPath $staged).Hash -ne $expected) { throw 'Staged copy verification failed' }
        if (Test-Path -LiteralPath $destination) {
            Move-Item -LiteralPath $destination -Destination $backup
        }
        $publishing = $true
        Move-Item -LiteralPath $staged -Destination $destination
        if ((Get-FileHash -LiteralPath $destination).Hash -ne $expected) { throw 'Published copy verification failed' }
        $committed = $true
    } catch {
        $failure = $plugin.Name + ': ' + $_.Exception.Message
        if (!$committed -and $backup -and (Test-Path -LiteralPath $backup)) {
            try {
                if (Test-Path -LiteralPath $destination) {
                    Remove-Item -LiteralPath $destination -Recurse -Force
                }
                Move-Item -LiteralPath $backup -Destination $destination
            } catch {
                $keepBackup = $true
                $failure += "; Recovery failed. Previous installation retained at $backup. " + $_.Exception.Message
            }
        } elseif ($publishing -and (Test-Path -LiteralPath $destination)) {
            try { Remove-Item -LiteralPath $destination -Recurse -Force } catch {
                $keepBackup = $true
                $failure += "; Failed to remove incomplete installation at $destination. " + $_.Exception.Message
            }
        }
    }
    if ($transaction -and !$keepBackup -and (Test-Path -LiteralPath $transaction)) {
        try { Remove-Item -LiteralPath $transaction -Recurse -Force } catch {
            $failure += "; Failed to clean installation transaction at $transaction. " + $_.Exception.Message
        }
    }
    if ($failure) { $failures += $failure }
}
if ($failures.Count -gt 0) {
    $failures -join [Environment]::NewLine | Out-File -LiteralPath $log -Encoding utf8
    exit 1
}
POWERSHELL
    ps_command="\$directory = $(powershell_literal "$win_dir"); \$log = $(powershell_literal "$win_log");
\$plugins = @(${ps_plugins%, });
$ps_body"
    ps_encoded=$(printf '%s' "$ps_command" | iconv -f UTF-8 -t UTF-16LE | base64 | tr -d '\r\n')
    if ! powershell.exe -NoProfile -Command "\$ErrorActionPreference = 'Stop'; \$p = Start-Process powershell -Verb RunAs -Wait -PassThru -ArgumentList '-NoProfile','-EncodedCommand','$ps_encoded'; exit \$p.ExitCode"; then
        if [ -s "$log_file" ]; then
            print_error "$(< "$log_file")"
            print_yellow "Close any DAW that has the plugins loaded, such as Ableton Live, and try again"
        fi
        rm -f "$log_file"
        print_error_and_exit "Elevated install to $VST3_DIR failed or was cancelled"
    fi
    rm -f "$log_file"
}

# Installs every VST3 into the plugin folder.
# On Windows, the plugins whose copy failed safely are retried together in one elevated PowerShell.
install_vst3s() {
    local verify_signature=false index source name status
    if [ "$BASH_PLATFORM" = "windows" ]; then
        # The system-wide VST3 folder, which needs an elevated shell to write to.
        VST3_DIR="$(cygpath -u "$COMMONPROGRAMFILES")/VST3"
    else
        VST3_DIR="$HOME/Library/Audio/Plug-Ins/VST3"
        verify_signature=true
    fi
    ELEVATED_SOURCES=()
    ELEVATED_NAMES=()
    INSTALLED_VST3S=()
    for index in "${!BUNDLES[@]}"; do
        name=$(basename "${BUNDLES[$index]}")
        source="${BUNDLES[$index]}"
        if [ "$BASH_PLATFORM" = "windows" ]; then
            # Windows hosts expect a plain .vst3 file, so the DLL inside the bundle is installed instead of the bundle folder.
            source="${BUNDLES[$index]}/Contents/x86_64-win/$name"
        fi
        INSTALLED_VST3S+=("$VST3_DIR/$name")
        if install_replacement "$source" "$VST3_DIR/$name" "$verify_signature"; then
            print_green "Installed: $VST3_DIR/$name"
            continue
        else
            status=$?
        fi
        if [ "$BASH_PLATFORM" != "windows" ] || [ "$status" -eq 2 ]; then
            print_error_and_exit "Failed to install $name to $VST3_DIR"
        fi
        # There is no sudo on Windows, so staging is repeated in an elevated PowerShell after a safe failure.
        ELEVATED_SOURCES+=("$source")
        ELEVATED_NAMES+=("$name")
    done
    if [ ${#ELEVATED_SOURCES[@]} -gt 0 ]; then
        install_vst3_elevated
        for name in "${ELEVATED_NAMES[@]}"; do
            print_green "Installed: $VST3_DIR/$name"
        done
    fi
}

# Installs every Audio Unit into the user's Components folder and restarts the component registry once.
install_audio_units() {
    local components_dir="$HOME/Library/Audio/Plug-Ins/Components" bundle
    for bundle in "${AU_BUNDLES[@]}"; do
        install_replacement "$bundle" "$components_dir/$(basename "$bundle")" true
        print_green "Installed: $components_dir/$(basename "$bundle")"
    done
    # The Audio Unit registry caches components, so it is restarted to pick up the new builds.
    killall -q AudioComponentRegistrar || true
}

# Installs the Standalone container app and registers its AUv3 extension.
# Hosts discover AUv3 extensions through Launch Services and PlugInKit, not the Components folder.
install_auv3() {
    local applications_dir="$HOME/Applications"
    local destination="$applications_dir/ImageControl AUv3.app"
    install_replacement "$AUV3_APP" "$destination" true
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister" \
        -f -R "$destination"
    pluginkit -a "$destination/Contents/PlugIns/ImageControl AUv3.appex"
    killall -q AudioComponentRegistrar || true
    print_green "Installed: $destination"
}

# Validates an installed Audio Unit with strict auval. The argument is its plugin code.
validate_audio_unit() {
    local code="aufx $1 Esgr"
    require_command auval
    # The restarted registry takes a moment to list the new component, and auval fails until it does.
    # The listing is captured before matching.
    # With pipefail, an early grep -q exit would fail the pipeline through auval's SIGPIPE even when it is listed.
    local attempt listing
    for attempt in $(seq 1 30); do
        if listing=$(auval -a 2> /dev/null) && grep -q "$code" <<< "$listing"; then
            break
        fi
        if [ "$attempt" -eq 30 ]; then
            print_error_and_exit "The Audio Unit did not register: $code"
        fi
        sleep 1
    done
    print_magenta "Validating the Audio Unit $code with auval"
    # Word splitting passes the type, subtype, and manufacturer as separate arguments.
    # shellcheck disable=SC2086
    auval -strict -v $code
}

# Builds the plugins, then installs and optionally validates the selected formats.
install_plugin() {
    parse_arguments "$@"
    if [ "$BASH_PLATFORM" != "mac" ] && [ "$BASH_PLATFORM" != "windows" ]; then
        print_error_and_exit "Platform is not supported yet"
    fi
    if [ "$NOTARIZE" = true ]; then
        require_mac_developer_signing false
    fi

    print_magenta "Building the plugins with xtask build ${BUILD_OPTIONS[*]}"
    run_xtask build "${BUILD_OPTIONS[@]}"

    # Each Audio Unit is built next to its VST3 in the same artefacts folder.
    BUNDLES=()
    local index bundle build_dir
    build_dir=$(plugin_build_dir "$BUILD_TYPE" "$USE_NINJA")
    AU_BUNDLES=()
    AU_SUBTYPES=()
    for index in "${!PLUGIN_PRODUCTS[@]}"; do
        plugin_read_product "${PLUGIN_PRODUCTS[$index]}"
        bundle=$(plugin_vst3_bundle "$build_dir" "$BUILD_TYPE" "$PRODUCT_TARGET" "$PRODUCT_NAME")
        BUNDLES+=("$bundle")
        AU_BUNDLES+=("$(dirname "$(dirname "$bundle")")/AU/$PRODUCT_NAME.component")
        AU_SUBTYPES+=("$PRODUCT_AU_SUBTYPE")
    done
    # The artefacts folder of the bundle is named after the selected build type.
    AUV3_APP=$(plugin_auv3_app "$(basename "$(dirname "$(dirname "${BUNDLES[0]}")")")")

    if [ "$NOTARIZE" = true ]; then
        for bundle in "${BUNDLES[@]}" "${AU_BUNDLES[@]}"; do
            notarize_mac_artifact "$bundle" --staple
        done
    fi

    install_vst3s
    if [ "$BASH_PLATFORM" = "mac" ]; then
        install_audio_units
    fi
    if [ "$INSTALL_AUV3" = true ]; then
        install_auv3
    fi

    if [ "$VALIDATE" = true ]; then
        if [ "$BASH_PLATFORM" = "mac" ]; then
            local subtype
            for subtype in "${AU_SUBTYPES[@]}"; do
                validate_audio_unit "$subtype"
            done
        fi
        if [ "$INSTALL_AUV3" = true ]; then
            validate_audio_unit Egi3
        fi
        for bundle in "${INSTALLED_VST3S[@]}"; do
            plugin_validate_vst3 "$bundle" "$VALIDATION_LEVEL"
        done
    fi
}

install_plugin "$@"
