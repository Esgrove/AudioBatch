#!/bin/bash
set -eo pipefail

# Shell helpers shared by the C++ and Rust project scripts.
# Each project sources this through its own common.sh, which sets REPO to the project directory
# and adds the helpers specific to that project.

# The repository root, which is the directory of this script.
REPO_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export REPO_ROOT

# Set Bash platform script is running on (mac/windows/linux).
# BSD (Mac) and GNU (Linux & Git for Windows) core-utils implementations have some differences
# for example in the available command line options.
case "$(uname -s)" in
    "Darwin")
        BASH_PLATFORM="mac"
        ;;
    "MINGW"* | "MSYS"* | "CYGWIN"*)
        BASH_PLATFORM="windows"
        ;;
    "Windows_NT"*)
        BASH_PLATFORM="windows"
        ;;
    *)
        BASH_PLATFORM="linux"
        ;;
esac
export BASH_PLATFORM

# Print a message with green color
print_green() {
    printf "\e[1;49;32m%s\e[0m\n" "$1"
}

# Print a message with magenta color
print_magenta() {
    printf "\e[1;49;35m%s\e[0m\n" "$1"
}

# Print a message with red color
print_red() {
    printf "\e[1;49;31m%s\e[0m\n" "$1"
}

# Print a message with yellow color
print_yellow() {
    printf "\e[1;49;33m%s\e[0m\n" "$1"
}

# Print an error message to stderr without exiting
print_error() {
    print_red "ERROR: $1" >&2
}

# Print the calling script's USAGE text and exit.
# Use exit code if given as argument, otherwise default to 1.
print_usage_and_exit() {
    echo "$USAGE"
    exit "${1:-1}"
}

# Print an error message to stderr and exit the program.
# Use exit code if given as the second argument, otherwise default to 1.
print_error_and_exit() {
    print_error "$1"
    exit "${2:-1}"
}

# Exit with an error if the command given as the first argument is not found in path.
# The second argument is the error message, which defaults to saying the command was not found.
require_command() {
    if [ -z "$(command -v "$1")" ]; then
        print_error_and_exit "${2:-$1 not found in path}"
    fi
}

# On Windows, loads the Visual Studio x64 developer environment into this shell
# when the MSVC compiler is not on PATH, so that Ninja builds work from a plain Git Bash.
# Does nothing on other platforms or when cl is already available.
load_msvc_environment() {
    if [ "$BASH_PLATFORM" != "windows" ] || command -v cl > /dev/null 2>&1; then
        return 0
    fi

    local program_files_x86 vswhere install_dir vcvars
    program_files_x86=$(cmd.exe //c "echo %ProgramFiles(x86)%" 2> /dev/null | tr -d '\r')
    vswhere="$(cygpath -u "$program_files_x86")/Microsoft Visual Studio/Installer/vswhere.exe"
    if [ ! -x "$vswhere" ]; then
        print_error_and_exit "cl not found on PATH and vswhere.exe is missing. Install Visual Studio with the C++ tools or use a developer command prompt."
    fi
    install_dir=$("$vswhere" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | tr -d '\r')
    if [ -z "$install_dir" ]; then
        print_error_and_exit "No Visual Studio installation with the C++ tools found."
    fi
    vcvars=$(cygpath -w "$install_dir/VC/Auxiliary/Build/vcvars64.bat")

    print_magenta "Loading the Visual Studio developer environment..."
    # A temporary batch file avoids the quoting problems of passing a path with spaces through cmd.exe /c.
    local batch_file
    batch_file=$(mktemp --suffix=.bat)
    printf '@echo off\r\ncall "%s" > nul 2> nul\r\nset\r\n' "$vcvars" > "$batch_file"
    local env_dump
    env_dump=$(cmd.exe //c "$(cygpath -w "$batch_file")")
    rm -f "$batch_file"

    local name value line
    while IFS= read -r line; do
        line=${line%$'\r'}
        name=${line%%=*}
        value=${line#*=}
        # Skip cmd's per-drive entries such as =C: and anything that is not a valid variable name.
        if [[ ! "$name" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
            continue
        fi
        if [ "${name^^}" = "PATH" ]; then
            PATH="$(cygpath -u -p "$value")"
            export PATH
        else
            export "$name=$value"
        fi
    done <<< "$env_dump"

    if ! command -v cl > /dev/null 2>&1; then
        print_error_and_exit "cl is still not on PATH after loading $vcvars"
    fi
}

# Runs the repository task runner in the repository root.
# An installed audiobatch-xtask that was built from these sources skips the check of Cargo for changes.
run_xtask() {
    if command -v audiobatch-xtask > /dev/null 2>&1 && (cd "$REPO_ROOT" && audiobatch-xtask is-current) 2> /dev/null; then
        (cd "$REPO_ROOT" && audiobatch-xtask "$@")
    else
        (cd "$REPO_ROOT" && cargo xtask "$@")
    fi
}

# Installs the task runner of this checkout with Cargo unless the installed one is current.
# A linked worktree never replaces the binary of the main checkout, and a failed installation is not an error,
# because run_xtask falls back to Cargo.
install_xtask() {
    require_command cargo "Cargo not found in path. Maybe install rustup?"
    if [ "$(git -C "$REPO_ROOT" rev-parse --path-format=absolute --git-dir)" != \
        "$(git -C "$REPO_ROOT" rev-parse --path-format=absolute --git-common-dir)" ]; then
        return
    fi
    if command -v audiobatch-xtask > /dev/null 2>&1 && (cd "$REPO_ROOT" && audiobatch-xtask is-current) 2> /dev/null; then
        return
    fi
    print_magenta "Installing audiobatch-xtask..."
    if ! (cd "$REPO_ROOT" && cargo install --quiet --locked --force --profile xtask --path rust/crates/xtask); then
        print_yellow "Installing audiobatch-xtask failed, using cargo xtask instead."
    fi
}

# Parse root wrapper scope and help once, leaving project-specific options intact for their own parsers.
# The first two arguments select the child script and whether the wrapper exposes the independent plugin.
# Parsed output variables are consumed by the root wrapper that sources this library.
# shellcheck disable=SC2034
parse_project_arguments() {
    local script="$1" allow_plugin="$2" argument
    shift 2
    PROJECT_SCOPE=all
    PROJECTS=(cpp rust)
    case "${1:-}" in
        cpp | rust)
            PROJECT_SCOPE="$1"
            PROJECTS=("$1")
            shift
            ;;
        plugins | image-control)
            if [ "$allow_plugin" = true ]; then
                PROJECT_SCOPE=plugins
                PROJECTS=()
                shift
            fi
            ;;
    esac
    PROJECT_ARGUMENTS=("$@")
    PROJECT_CHECK=false
    for argument in "$@"; do
        case "$argument" in
            -c | --check)
                PROJECT_CHECK=true
                ;;
            -h | --help)
                case "$PROJECT_SCOPE" in
                    all) print_usage_and_exit 0 ;;
                    plugins) "$REPO_ROOT/plugins/$script" --help ;;
                    *) "$REPO_ROOT/$PROJECT_SCOPE/$script" "$@" ;;
                esac
                exit 0
                ;;
        esac
    done
}

# Execute the selected applications after parsing, stopping at the first failed child script.
run_project_scripts() {
    local script="$1" project
    shift
    for project in "${PROJECTS[@]}"; do
        print_magenta "Running $project/$script $*"
        "$REPO_ROOT/$project/$script" "$@"
    done
}

# Install the shell completions of a CLI binary that has the completion subcommand,
# for the shells of this platform: bash and PowerShell on Windows, zsh on macOS, and zsh and bash on Linux.
# The first argument is the binary, a name in path or a path to it.
# The second argument is "true" to only print the result summary, without the setup notes for each shell.
install_shell_completions() {
    local binary="$1"
    local silent="${2:-false}"
    local command_name
    command_name=$(basename "$binary" .exe)

    local shells
    case "$BASH_PLATFORM" in
        "windows")
            shells=(bash powershell)
            ;;
        "mac")
            shells=(zsh)
            ;;
        *)
            shells=(zsh bash)
            ;;
    esac

    print_magenta "Installing $command_name shell completions for: ${shells[*]}"

    local completion_args=(--install)
    if [ "$silent" = false ]; then
        completion_args+=(--verbose)
    fi

    local failed_shells=()
    local installed_count=0
    local shell
    for shell in "${shells[@]}"; do
        if "$binary" completion "$shell" "${completion_args[@]}"; then
            installed_count=$((installed_count + 1))
        else
            print_red "Failed to install $shell completion for $command_name"
            failed_shells+=("$shell")
        fi
    done

    if [ ${#failed_shells[@]} -gt 0 ]; then
        print_error_and_exit "Failed completions: ${failed_shells[*]}"
    fi

    print_green "Successfully installed $installed_count completion(s)"

    if [ "$silent" = true ]; then
        return
    fi

    # The single quoted lines are printed literally for the user to copy.
    # shellcheck disable=SC2016
    for shell in "${shells[@]}"; do
        case "$shell" in
            bash)
                echo ""
                print_yellow "Note: For bash completions, ensure your .bashrc sources files from ~/.bash_completion.d/"
                echo "Add to your .bashrc if not already present:"
                echo '  for file in ~/.bash_completion.d/*; do'
                echo '      [ -f "$file" ] && source "$file"'
                echo '  done'
                ;;
            zsh)
                echo ""
                if [ -d "$HOME/.oh-my-zsh/custom/plugins" ]; then
                    print_yellow "Note: oh-my-zsh detected. Add the plugin to your .zshrc plugins list:"
                    echo "  plugins=(... $command_name)"
                else
                    print_yellow "Note: For zsh completions, ensure your .zshrc includes the completions directory in fpath:"
                    echo '  fpath=(~/.zsh/completions $fpath)'
                    echo '  autoload -Uz compinit && compinit'
                fi
                ;;
            powershell)
                echo ""
                print_yellow "Note: PowerShell completions are installed to ~/Documents/PowerShell/completions/"
                echo "Ensure your PowerShell profile loads completions from that directory."
                echo 'Add to your $PROFILE if not already present:'
                echo '  Get-ChildItem "$HOME\Documents\PowerShell\completions\*.ps1" | ForEach-Object { . $_ }'
                ;;
        esac
    done
}

# Load KEY=VALUE lines from the git-ignored .env.local in the repository root.
# Variables that are already set in the environment take precedence over the file.
load_env_local() {
    local file="$REPO_ROOT/.env.local" line key value
    [ -f "$file" ] || return 0
    # Child scripts inherit the loaded variables and the marker, so the file is read and reported only once.
    [ -z "${AUDIOBATCH_ENV_LOCAL_LOADED:-}" ] || return 0
    export AUDIOBATCH_ENV_LOCAL_LOADED=1
    print_green "Found $file, using its values for variables not set in the environment" >&2
    while IFS= read -r line || [ -n "$line" ]; do
        line="${line#"${line%%[![:space:]]*}"}"
        case "$line" in
            '' | '#'*) continue ;;
        esac
        key="${line%%=*}"
        value="${line#*=}"
        value="${value%\"}"
        value="${value#\"}"
        if [[ "$key" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] && [ -z "${!key+x}" ]; then
            export "$key=$value"
        fi
    done < "$file"
}
load_env_local

# Placeholder Apple Developer account configuration for macOS Developer ID signing and notarization.
# Values come from the environment, then .env.local, then these defaults.
# Local builds remain ad-hoc (-) by default until CODESIGN_IDENTITY or --sign/--notarize is requested.
APPLE_TEAM_ID="${APPLE_TEAM_ID:-TEAMID0000}"
APPLE_ID="${APPLE_ID:-developer@example.com}"
APPLE_NOTARY_PROFILE="${APPLE_NOTARY_PROFILE:-audiobatch-notary}"
APPLE_DEVELOPER_ORG="${APPLE_DEVELOPER_ORG:-Esgrove}"
export APPLE_TEAM_ID APPLE_ID APPLE_NOTARY_PROFILE APPLE_DEVELOPER_ORG

# Select --timestamp=none for local ad-hoc signing and --timestamp for Developer ID signing.
mac_codesign_timestamp_arg() {
    local identity="${1:--}"
    if [ "$identity" = "-" ]; then
        echo "--timestamp=none"
    else
        echo "--timestamp"
    fi
}

# Return 0 when the given codesign identity is a real certificate rather than ad-hoc (-).
mac_is_developer_id_identity() {
    local identity="${1:-}"
    [ -n "$identity" ] && [ "$identity" != "-" ]
}

# Print the Developer ID Application identity configured via CODESIGN_IDENTITY or derived from APPLE_TEAM_ID.
default_mac_developer_app_identity() {
    if mac_is_developer_id_identity "${CODESIGN_IDENTITY:-}"; then
        echo "$CODESIGN_IDENTITY"
    else
        echo "Developer ID Application: $APPLE_DEVELOPER_ORG ($APPLE_TEAM_ID)"
    fi
}

# Print the Developer ID Installer identity configured via INSTALLER_SIGN_IDENTITY or derived from APPLE_TEAM_ID.
default_mac_installer_identity() {
    if [ -n "${INSTALLER_SIGN_IDENTITY:-}" ]; then
        echo "$INSTALLER_SIGN_IDENTITY"
    else
        echo "Developer ID Installer: $APPLE_DEVELOPER_ORG ($APPLE_TEAM_ID)"
    fi
}

# Print setup instructions for the separate Apple Developer account placeholders and exit with status 1.
print_mac_signing_setup_and_exit() {
    local reason="$1"
    print_error "$reason"
    cat >&2 << EOF

Configure your Apple Developer credentials in the environment before running with --sign or --notarize:
  export APPLE_TEAM_ID="YOURTEAMID"
  export CODESIGN_IDENTITY="Developer ID Application: $APPLE_DEVELOPER_ORG (\$APPLE_TEAM_ID)"
  export INSTALLER_SIGN_IDENTITY="Developer ID Installer: $APPLE_DEVELOPER_ORG (\$APPLE_TEAM_ID)"

For notarization, store an app-specific password once in your login keychain:
  xcrun notarytool store-credentials "$APPLE_NOTARY_PROFILE" \\
      --apple-id "your-apple-id@example.com" \\
      --team-id "\$APPLE_TEAM_ID" \\
      --password "<app-specific-password>"
  export APPLE_NOTARY_PROFILE="$APPLE_NOTARY_PROFILE"

Or provide credentials directly via APPLE_ID, APPLE_TEAM_ID, and APPLE_APP_SPECIFIC_PASSWORD.
Inspect installed signing identities with: security find-identity -v
EOF
    exit 1
}

# Validate that Developer ID signing certificates are configured and present in the keychain.
# Pass "true" as the first argument when an Installer certificate (.pkg) is also required.
require_mac_developer_signing() {
    local need_installer="${1:-false}"
    if [ "$BASH_PLATFORM" != mac ]; then
        print_error_and_exit "macOS code signing and notarization are only supported on macOS."
    fi
    require_command codesign
    require_command security

    local app_identity
    app_identity=$(default_mac_developer_app_identity)
    if [[ "$app_identity" == *"TEAMID0000"* ]] || ! mac_is_developer_id_identity "$app_identity"; then
        print_mac_signing_setup_and_exit "CODESIGN_IDENTITY is still using placeholder '$app_identity'."
    fi

    local available_identities
    available_identities=$(security find-identity -v 2> /dev/null || true)
    if ! grep -Fq "$app_identity" <<< "$available_identities"; then
        print_mac_signing_setup_and_exit "Signing certificate not found in keychain: $app_identity"
    fi
    export CODESIGN_IDENTITY="$app_identity"

    if [ "$need_installer" = true ]; then
        local installer_identity
        installer_identity=$(default_mac_installer_identity)
        if [[ "$installer_identity" == *"TEAMID0000"* ]]; then
            print_mac_signing_setup_and_exit "INSTALLER_SIGN_IDENTITY is still using placeholder '$installer_identity'."
        fi
        if ! grep -Fq "$installer_identity" <<< "$available_identities"; then
            print_mac_signing_setup_and_exit "Installer signing certificate not found in keychain: $installer_identity"
        fi
        export INSTALLER_SIGN_IDENTITY="$installer_identity"
    fi
}

# Sign a completed macOS .app bundle after every executable, icon, license, and resource has been copied.
# An explicit identity must succeed. An unset or empty identity selects ad-hoc signing, never keychain discovery.
# Hardened Runtime is enabled with plugin-hosting entitlements so third-party VST3/AU/CLAP plugins can load in-process.
sign_mac_app_bundle() {
    local bundle="$1"
    local entitlements="$REPO_ROOT/assets/macos.entitlements"
    local identity="${CODESIGN_IDENTITY:--}"
    local timestamp_arg
    timestamp_arg=$(mac_codesign_timestamp_arg "$identity")

    if [ "$BASH_PLATFORM" != mac ]; then
        print_error "macOS app signing is only supported on macOS."
        return 1
    fi
    plutil -lint -s "$entitlements" || return
    plutil -lint -s "$bundle/Contents/Info.plist" || return
    print_magenta "Signing $(basename "$bundle") with identity: $identity"
    codesign --force --sign "$identity" --options runtime "$timestamp_arg" \
        --entitlements "$entitlements" "$bundle" || return
    codesign --verify --deep --strict --verbose=2 "$bundle" || return
}

# Sign a standalone macOS CLI Mach-O executable with Hardened Runtime and plugin-hosting entitlements.
# Arguments: <binary-path> <bundle-identifier>
sign_mac_cli_binary() {
    local binary="$1"
    local identifier="$2"
    local entitlements="$REPO_ROOT/assets/macos.entitlements"
    local identity="${CODESIGN_IDENTITY:--}"
    local timestamp_arg
    timestamp_arg=$(mac_codesign_timestamp_arg "$identity")

    if [ "$BASH_PLATFORM" != mac ]; then
        print_error "macOS CLI signing is only supported on macOS."
        return 1
    fi
    if [ ! -f "$binary" ]; then
        print_error "CLI binary not found for signing: $binary"
        return 1
    fi
    if [ -z "$identifier" ]; then
        print_error "A Mach-O identifier is required when signing $binary."
        return 1
    fi
    plutil -lint -s "$entitlements" || return
    print_magenta "Signing $(basename "$binary") ($identifier) with identity: $identity"
    codesign --force --sign "$identity" --identifier "$identifier" --options runtime "$timestamp_arg" \
        --entitlements "$entitlements" "$binary" || return
    codesign --verify --strict --verbose=2 "$binary" || return
}

# Sign a loadable macOS plugin bundle (.vst3 or .component) with Hardened Runtime and no entitlements.
# Loadable MH_BUNDLE binaries inherit process entitlements from their host DAW and must not carry host entitlements.
sign_mac_plugin_bundle() {
    local bundle="$1"
    local identity="${CODESIGN_IDENTITY:--}"
    local timestamp_arg
    timestamp_arg=$(mac_codesign_timestamp_arg "$identity")

    if [ "$BASH_PLATFORM" != mac ]; then
        print_error "macOS plugin signing is only supported on macOS."
        return 1
    fi
    if [ ! -d "$bundle" ]; then
        print_error "Plugin bundle not found for signing: $bundle"
        return 1
    fi
    plutil -lint -s "$bundle/Contents/Info.plist" || return
    print_magenta "Signing $(basename "$bundle") with identity: $identity"
    codesign --force --sign "$identity" --options runtime "$timestamp_arg" "$bundle" || return
    codesign --verify --deep --strict --verbose=2 "$bundle" || return
}

# Submit a signed macOS .pkg, bundle (.app/.vst3/.component), or CLI binary to Apple's notary service and wait.
# Pass --staple as the second argument to staple the notarization ticket to bundles and .pkg installers.
notarize_mac_artifact() (
    # Credentials must never reach shell traces. The subshell preserves the caller's tracing state on every exit.
    set +x
    local artifact="$1"
    local staple_flag="${2:-}"
    if [ "$BASH_PLATFORM" != mac ]; then
        print_error "macOS notarization is only supported on macOS."
        return 1
    fi
    if [ ! -e "$artifact" ]; then
        print_error "Artifact to notarize does not exist: $artifact"
        return 1
    fi
    require_command xcrun

    local auth_args=()
    if [ -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]; then
        if [ "$APPLE_ID" = "developer@example.com" ] || [ "$APPLE_TEAM_ID" = "TEAMID0000" ]; then
            print_mac_signing_setup_and_exit "APPLE_ID or APPLE_TEAM_ID is still set to its placeholder value."
        fi
        auth_args=(--apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_SPECIFIC_PASSWORD")
    else
        if [ "$APPLE_TEAM_ID" = "TEAMID0000" ] && [ "$APPLE_NOTARY_PROFILE" = "audiobatch-notary" ]; then
            print_mac_signing_setup_and_exit "Notarization credentials are still set to placeholder defaults."
        fi
        auth_args=(--keychain-profile "$APPLE_NOTARY_PROFILE")
    fi

    case "$artifact" in
        *.pkg)
            if ! pkgutil --check-signature "$artifact" > /dev/null 2>&1; then
                print_mac_signing_setup_and_exit "Cannot notarize unsigned installer package: $artifact"
            fi
            ;;
        *)
            local signature_details
            signature_details=$(codesign -dv "$artifact" 2>&1 || true)
            if grep -Fq "Signature=adhoc" <<< "$signature_details" || ! grep -Fq "Authority=Developer ID" <<< "$signature_details"; then
                print_mac_signing_setup_and_exit "Artifact must be signed with a Developer ID certificate before notarization: $artifact"
            fi
            ;;
    esac

    local submit_path="$artifact"
    local temp_dir=""
    case "$artifact" in
        *.pkg | *.dmg | *.zip) ;;
        *)
            temp_dir=$(mktemp -d "${TMPDIR:-/tmp}/audiobatch-notary.XXXXXXXX")
            submit_path="$temp_dir/$(basename "$artifact").zip"
            /usr/bin/ditto -c -k --keepParent "$artifact" "$submit_path"
            ;;
    esac

    print_magenta "Submitting $(basename "$artifact") to Apple notary service..."
    local status=0
    xcrun notarytool submit "$submit_path" "${auth_args[@]}" --wait || status=$?
    if [ -n "$temp_dir" ]; then
        rm -rf "$temp_dir"
    fi
    if [ "$status" -ne 0 ]; then
        print_error "Notarization failed for $artifact"
        return "$status"
    fi

    if [ "$staple_flag" = "--staple" ]; then
        case "$artifact" in
            *.pkg | *.dmg | *.app | *.vst3 | *.component)
                print_magenta "Stapling notarization ticket to $(basename "$artifact")..."
                xcrun stapler staple "$artifact" || return
                xcrun stapler validate "$artifact" || return
                ;;
        esac
    fi

    case "$artifact" in
        *.pkg)
            spctl --assess -vv --type install "$artifact" || return
            ;;
        *.app)
            spctl --assess -vv --type execute "$artifact" || return
            ;;
    esac
    print_green "Notarized: $artifact"
)

# Require compiler support for the fixed M1 distribution baseline without an early-exiting output pipeline.
require_mac_dist_rustc() {
    require_command rustc
    local configuration
    if ! configuration=$(rustc --target aarch64-apple-darwin --print cfg -C target-cpu=apple-m1 2>&1); then
        print_error_and_exit "Cannot check Rust M1 distribution support: $configuration"
    fi
    if [[ "$configuration" == *"not a recognized processor"* ]]; then
        print_error_and_exit "Installed rustc does not support the required apple-m1 distribution baseline."
    fi
}

# Accept the historical CPU option only for the fixed distribution baseline.
require_mac_dist_cpu() {
    [ "$1" = apple-m1 ] || print_error_and_exit "Distribution installers target apple-m1 only. Use build.sh for native builds."
}

# Refuse cached CMake configurations that could silently reuse native or incompatible distribution targets.
require_mac_dist_cmake_cache() {
    local cache="$1/CMakeCache.txt" entry key value
    [ -f "$cache" ] || print_error_and_exit "Missing distribution configuration. Rebuild without --reuse or --no-build."
    for entry in \
        'CMAKE_BUILD_TYPE=Release' \
        'CMAKE_OSX_ARCHITECTURES=arm64' \
        'CMAKE_OSX_DEPLOYMENT_TARGET=15.0' \
        'AUDIOBATCH_NATIVE_CPU=OFF' \
        'AUDIOBATCH_TARGET_CPU=apple-m1'; do
        key="${entry%%=*}"
        value=$(awk -F= -v key="$key" '$1 ~ "^" key ":[A-Z_]+$" { print substr($0, index($0, "=") + 1) }' "$cache")
        if [ "$value" != "${entry#*=}" ]; then
            print_error_and_exit "Incompatible distribution configuration: $entry. Rebuild without --reuse or --no-build."
        fi
    done
}

# Hash the exact build artifact, including all bundle resources and symlinks, before staging changes its signature.
mac_dist_artifact_hash() {
    local artifact="$1"
    if [ -d "$artifact" ]; then
        COPYFILE_DISABLE=1 /usr/bin/tar -cf - -C "$artifact" . | shasum -a 256 | cut -d ' ' -f 1
    elif [ -f "$artifact" ]; then
        shasum -a 256 "$artifact" | cut -d ' ' -f 1
    else
        print_error "Distribution artifact is missing: $artifact"
        return 1
    fi
}

# Record a successful fixed-baseline build or require its unchanged bytes when packaging without a build.
# Arguments: <stamp> <artifact> <version> <no-build>
verify_mac_dist_artifact() {
    local stamp="$1" artifact="$2" version="$3" no_build="$4" identity stored
    identity="arm64 apple-m1 macOS-15.0 Release $version $(mac_dist_artifact_hash "$artifact")" || return
    if [ "$no_build" = true ]; then
        stored=""
        if [ -f "$stamp" ]; then
            IFS= read -r stored < "$stamp" || true
        fi
        [ "$stored" = "$identity" ] || print_error_and_exit "Unverified or changed distribution artifact: $artifact. Rebuild without --no-build."
    else
        printf '%s\n' "$identity" > "$stamp"
    fi
}

# Build a non-relocatable macOS component .pkg for a staged root containing one bundle (.app, .vst3, or .component).
# Disabling BundleIsRelocatable prevents macOS Installer from redirecting installs into a developer's build folder.
build_mac_bundle_component_pkg() {
    local component_root="$1"
    local identifier="$2"
    local version="$3"
    local output_pkg="$4"
    local scripts_dir="${5:-}"
    local component_plist="${output_pkg%.pkg}-component.plist"

    pkgbuild --analyze --root "$component_root" "$component_plist" > /dev/null
    plutil -replace 0.BundleIsRelocatable -bool false "$component_plist"
    plutil -replace 0.BundleIsVersionChecked -bool false "$component_plist"
    plutil -lint -s "$component_plist"

    local pkg_args=(
        --root "$component_root"
        --component-plist "$component_plist"
        --identifier "$identifier"
        --version "$version"
        --install-location /
    )
    if [ -n "$scripts_dir" ]; then
        pkg_args+=(--scripts "$scripts_dir")
    fi
    pkgbuild "${pkg_args[@]}" "$output_pkg" > /dev/null
}

# The installer logo size and its margins from the bottom left corner of the installer window, in points.
# The left margin lines the logo up below the step list, and the bottom margin with the bottom of the content box.
MAC_INSTALLER_LOGO_SIZE=120
MAC_INSTALLER_LOGO_LEFT_MARGIN=36
MAC_INSTALLER_LOGO_BOTTOM_MARGIN=52

# Write the installer background logo as a TIFF with 1x and 2x representations, so it stays sharp on Retina displays.
# The installer draws the background unscaled in the bottom left corner of the window.
# Transparent padding places the logo, centered padding on both axes, since only the left and bottom margins show.
write_mac_installer_logo() {
    local source_png="$1"
    local output_tiff="$2"
    require_command sips
    require_command tiffutil
    local work_dir scale size
    work_dir=$(mktemp -d)
    for scale in 1 2; do
        size=$((MAC_INSTALLER_LOGO_SIZE * scale))
        sips --resampleHeightWidthMax "$size" "$source_png" --out "$work_dir/icon@${scale}x.png" > /dev/null
        sips --padToHeightWidth \
            "$((size + 2 * MAC_INSTALLER_LOGO_BOTTOM_MARGIN * scale))" \
            "$((size + 2 * MAC_INSTALLER_LOGO_LEFT_MARGIN * scale))" \
            --setProperty dpiWidth "$((72 * scale))" --setProperty dpiHeight "$((72 * scale))" \
            "$work_dir/icon@${scale}x.png" --out "$work_dir/logo@${scale}x.png" > /dev/null
    done
    tiffutil -cathidpicheck "$work_dir/logo@1x.png" "$work_dir/logo@2x.png" -out "$output_tiff" > /dev/null
    rm -rf "$work_dir"
}

# Assemble, optionally sign with Developer ID Installer, and optionally notarize + staple a productbuild .pkg archive.
finalize_mac_distribution_pkg() {
    local distribution_xml="$1"
    local resources_dir="$2"
    local packages_dir="$3"
    local output_pkg="$4"
    local sign_pkg="$5"
    local notarize_pkg="$6"

    mkdir -p "$(dirname "$output_pkg")"
    rm -f "$output_pkg"

    local product_args=(
        --distribution "$distribution_xml"
        --resources "$resources_dir"
        --package-path "$packages_dir"
    )
    if [ "$sign_pkg" = true ]; then
        product_args+=(--sign "$INSTALLER_SIGN_IDENTITY" --timestamp)
    fi
    productbuild "${product_args[@]}" "$output_pkg" > /dev/null

    if [ "$sign_pkg" = true ]; then
        pkgutil --check-signature "$output_pkg"
    fi
    if [ "$notarize_pkg" = true ]; then
        notarize_mac_artifact "$output_pkg" --staple
    fi
}

# Parse the options shared by the package-windows.sh scripts, printing the calling script's USAGE for help.
# Sets OUTPUT_DIR, CLEAN_BUILD_DIR, REUSE_BUILD_DIR, NO_BUILD, and SIGN_INSTALLER for the caller.
# shellcheck disable=SC2034
parse_windows_package_arguments() {
    OUTPUT_DIR="$REPO_ROOT/dist/windows"
    CLEAN_BUILD_DIR=false
    REUSE_BUILD_DIR=false
    NO_BUILD=false
    SIGN_INSTALLER=false

    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -o | --output-dir)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                OUTPUT_DIR="$2"
                shift
                ;;
            -c | --clean)
                CLEAN_BUILD_DIR=true
                ;;
            -r | --reuse)
                REUSE_BUILD_DIR=true
                ;;
            -N | --no-build)
                NO_BUILD=true
                ;;
            -s | --sign)
                SIGN_INSTALLER=true
                ;;
            -v | --verbose)
                set -x
                ;;
            *)
                print_error "Unknown option: $1"
                print_usage_and_exit
                ;;
        esac
        shift
    done

    if [ "$CLEAN_BUILD_DIR" = true ] && { [ "$REUSE_BUILD_DIR" = true ] || [ "$NO_BUILD" = true ]; }; then
        print_error_and_exit "--clean cannot be combined with --reuse or --no-build."
    fi
    if [ "$BASH_PLATFORM" != windows ]; then
        print_error_and_exit "Windows installer packaging is only supported on Windows."
    fi
    mkdir -p "$OUTPUT_DIR"
    OUTPUT_DIR=$(cd "$OUTPUT_DIR" && pwd)
}

# Find ISCC, the command-line compiler of Inno Setup 7 or newer, and store its path in INNO_COMPILER.
# INNO_SETUP_COMPILER overrides the search, which then checks the winget per-user location,
# the machine-wide locations, and PATH.
# Each candidate must report version 7 or newer, because an Inno Setup 6 ISCC can come first on PATH.
require_inno_compiler() {
    local candidates=() candidate banner major
    if [ -n "${INNO_SETUP_COMPILER:-}" ]; then
        candidates+=("$(cygpath -u "$INNO_SETUP_COMPILER")")
    fi
    if [ -n "${LOCALAPPDATA:-}" ]; then
        candidates+=("$(cygpath -u "$LOCALAPPDATA")/Programs/Inno Setup 7/ISCC.exe")
    fi
    if [ -n "${PROGRAMFILES:-}" ]; then
        candidates+=("$(cygpath -u "$PROGRAMFILES")/Inno Setup 7/ISCC.exe")
        candidates+=("$(cygpath -u "$PROGRAMFILES") (x86)/Inno Setup 7/ISCC.exe")
    fi
    candidate=$(command -v ISCC 2> /dev/null || true)
    if [ -n "$candidate" ]; then
        candidates+=("$candidate")
    fi

    local version_pattern='Inno Setup ([0-9]+) Command-Line Compiler'
    for candidate in "${candidates[@]}"; do
        [ -f "$candidate" ] || continue
        banner=$("$candidate" -? 2>&1 || true)
        if [[ "$banner" =~ $version_pattern ]]; then
            major="${BASH_REMATCH[1]}"
            if [ "$major" -ge 7 ]; then
                INNO_COMPILER="$candidate"
                return
            fi
            print_yellow "Skipping Inno Setup $major compiler: $candidate"
        fi
    done
    print_error_and_exit "Inno Setup 7 not found. Install it with: winget install JRSoftware.InnoSetup.7, or set INNO_SETUP_COMPILER."
}

# Prepare the Authenticode sign tool that ISCC runs for the installed binaries, the setup, and the uninstaller.
# The certificate is either WINDOWS_SIGN_CERT_SHA1, the thumbprint of a certificate in the certificate store,
# or WINDOWS_SIGN_PFX with an optional WINDOWS_SIGN_PFX_PASSWORD.
# WINDOWS_TIMESTAMP_URL selects the RFC 3161 timestamp server.
# Stores the ISCC sign tool definition in WINDOWS_SIGN_TOOL.
require_windows_signing() {
    load_msvc_environment
    local signtool
    signtool=$(command -v signtool 2> /dev/null || true)
    if [ -z "$signtool" ]; then
        # The newest Windows SDK, for shells where the developer environment came without the SDK tools.
        signtool=$(find "$(cygpath -u "$PROGRAMFILES") (x86)/Windows Kits/10/bin" -path '*/x64/signtool.exe' 2> /dev/null |
            sort -V | tail -n 1)
    fi
    [ -n "$signtool" ] || print_error_and_exit "signtool.exe not found. Install the Windows SDK with Visual Studio."

    local certificate_args timestamp_url="${WINDOWS_TIMESTAMP_URL:-http://timestamp.digicert.com}"
    if [ -n "${WINDOWS_SIGN_CERT_SHA1:-}" ]; then
        certificate_args="/sha1 $WINDOWS_SIGN_CERT_SHA1"
    elif [ -n "${WINDOWS_SIGN_PFX:-}" ]; then
        [ -f "$WINDOWS_SIGN_PFX" ] || print_error_and_exit "WINDOWS_SIGN_PFX not found: $WINDOWS_SIGN_PFX"
        # ISCC replaces $q with a quote and $$ with a dollar sign in the sign tool command.
        certificate_args="/f \$q$(cygpath -w "$WINDOWS_SIGN_PFX")\$q"
        if [ -n "${WINDOWS_SIGN_PFX_PASSWORD:-}" ]; then
            certificate_args+=" /p \$q${WINDOWS_SIGN_PFX_PASSWORD//\$/\$\$}\$q"
        fi
    else
        print_error_and_exit "Signing needs WINDOWS_SIGN_CERT_SHA1 or WINDOWS_SIGN_PFX."
    fi
    WINDOWS_SIGN_TOOL="audiobatch=\$q$(cygpath -w "$signtool")\$q sign /fd SHA256 /td SHA256 /tr $timestamp_url $certificate_args \$f"
}

# Refuse cached CMake configurations that would package native-CPU or dynamic-runtime binaries.
require_windows_dist_cmake_cache() {
    local cache="$1/CMakeCache.txt" entry key value
    [ -f "$cache" ] || print_error_and_exit "Missing distribution configuration. Rebuild without --reuse or --no-build."
    for entry in \
        'CMAKE_BUILD_TYPE=Release' \
        'CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded' \
        'AUDIOBATCH_NATIVE_CPU=OFF'; do
        key="${entry%%=*}"
        value=$(awk -F= -v key="$key" '$1 ~ "^" key ":[A-Z_]+$" { print substr($0, index($0, "=") + 1) }' "$cache")
        if [ "$value" != "${entry#*=}" ]; then
            print_error_and_exit "Incompatible distribution configuration: $entry. Rebuild without --reuse or --no-build."
        fi
    done
}

# Fail when a Windows binary imports the Visual C++ runtime DLLs,
# so the installers never need the Visual C++ Redistributable.
# The arguments are the executables and plugin DLLs to check.
verify_static_crt() {
    load_msvc_environment
    require_command dumpbin "dumpbin not found. Install Visual Studio with the C++ tools."
    local binary imports
    for binary in "$@"; do
        imports=$(MSYS2_ARG_CONV_EXCL='*' dumpbin /nologo /dependents "$(cygpath -w "$binary")" | tr -d '\r')
        if grep -qiE '^\s*(vcruntime|msvcp|concrt|api-ms-win-crt-)[^ ]*\.dll' <<< "$imports"; then
            print_error "$binary links the Visual C++ runtime dynamically:"
            grep -iE '^\s*(vcruntime|msvcp|concrt|api-ms-win-crt-)' <<< "$imports" >&2
            exit 1
        fi
    done
    print_green "Verified the static Visual C++ runtime of $# binaries"
}

# Compile a Windows installer with Inno Setup 7.
# The arguments are the product .iss script, the staging directory, the product version,
# the output directory, and "true" to sign with the sign tool from require_windows_signing.
compile_windows_installer() {
    local script="$1" stage="$2" version="$3" output_dir="$4" sign="$5"
    local args=(
        -q
        "-dAppVersion=$version"
        "-dStageDir=$(cygpath -w "$stage")"
        "-dOutputDir=$(cygpath -w "$output_dir")"
        "-dRepoRoot=$(cygpath -w "$REPO_ROOT")"
    )
    if [ "$sign" = true ]; then
        args+=(-dSign "-s$WINDOWS_SIGN_TOOL")
    fi
    # Git Bash would otherwise rewrite the option values that look like paths.
    MSYS2_ARG_CONV_EXCL='*' "$INNO_COMPILER" "${args[@]}" "$(cygpath -w "$script")"
}

# The file name of the generated third-party notices in every distribution's license directory.
THIRD_PARTY_NOTICES_FILE="THIRD-PARTY-NOTICES.txt"
# Marks the section boundaries of the generated notices.
THIRD_PARTY_NOTICES_RULE="================================================================================"
export THIRD_PARTY_NOTICES_FILE THIRD_PARTY_NOTICES_RULE

# Starts a notices file with the product's own license and source statement.
# The arguments are the output file and the product name.
start_third_party_notices() {
    local output="$1" product="$2"
    mkdir -p "$(dirname "$output")"
    cat > "$output" << EOF
Third-party software notices for $product

$product is free software licensed under the GNU General Public License version 3.
Its complete source code is available at https://github.com/Esgrove/AudioBatch.
$product includes the following third-party software, each under its own license.

EOF
}

# Appends a section heading to a notices file.
append_third_party_notice_heading() {
    printf '%s\n%s\n%s\n\n' "$THIRD_PARTY_NOTICES_RULE" "$2" "$THIRD_PARTY_NOTICES_RULE" >> "$1"
}

# Appends one titled section with the full text of its license files to a notices file.
# The arguments are the output file, the section title, and one or more license files.
append_third_party_notice() {
    local output="$1" title="$2"
    shift 2
    local file
    for file in "$@"; do
        [ -f "$file" ] || print_error_and_exit "License file not found: $file"
    done
    append_third_party_notice_heading "$output" "$title"
    for file in "$@"; do
        cat "$file" >> "$output"
        printf '\n\n' >> "$output"
    done
}

# Appends one titled section with a short statement instead of a license file.
# The arguments are the output file, the section title, and the statement.
append_third_party_statement() {
    append_third_party_notice_heading "$1" "$2"
    printf '%s\n\n' "$3" >> "$1"
}

# Copies a notices file into the licenses directory of a macOS bundle, before the bundle is signed.
# The arguments are the notices file and the .app, .vst3, .clap, or .component bundle.
copy_third_party_notices_into_bundle() {
    mkdir -p "$2/Contents/Resources/licenses"
    cp "$1" "$2/Contents/Resources/licenses/"
}

# Appends the Roboto and Roboto Mono font licenses, since every application and plugin embeds both fonts.
append_roboto_font_notices() {
    append_third_party_notice "$1" "Roboto font (OFL-1.1)" "$REPO_ROOT/assets/Roboto-OFL.txt"
    append_third_party_notice "$1" "Roboto Mono font (OFL-1.1)" "$REPO_ROOT/assets/RobotoMono-OFL.txt"
}

# Appends the notices of JUCE and the third-party code its modules compile into the C++ binaries.
# The arguments are the output file and the product,
# "audiobatch" for the application and CLI, or "image-control" or "ms-control" for a plugin.
# The ASIO SDK is only built into the Windows application, and the AudioUnitSDK only into the macOS plugins.
append_juce_third_party_notices() {
    local output="$1" product="$2"
    local modules="$REPO_ROOT/cpp/JUCE/modules"
    local codecs="$modules/juce_audio_formats/codecs"
    local images="$modules/juce_graphics/image_formats"

    append_third_party_notice "$output" "JUCE (AGPL-3.0-only)" \
        "$REPO_ROOT/cpp/JUCE/LICENSE.md" \
        "$modules/juce_gui_extra/native/typescript/webview-interop/LICENSE-AGPL.md"
    append_third_party_notice "$output" "VST3 SDK (MIT)" \
        "$modules/juce_audio_processors_headless/format_types/VST3_SDK/LICENSE.txt"
    if { [ "$product" = "image-control" ] || [ "$product" = "ms-control" ]; } && [ "$BASH_PLATFORM" = "mac" ]; then
        append_third_party_notice "$output" "AudioUnitSDK (Apache-2.0)" \
            "$modules/juce_audio_plugin_client/AU/AudioUnitSDK/LICENSE.txt"
    fi
    if [ "$product" = "audiobatch" ] && [ "$BASH_PLATFORM" = "windows" ]; then
        append_third_party_notice "$output" "Steinberg ASIO SDK" "$modules/juce_audio_devices/native/asio/LICENSE.txt"
    fi
    append_third_party_notice "$output" "FLAC (BSD-3-Clause)" "$codecs/flac/Flac Licence.txt"
    append_third_party_notice "$output" "Ogg (BSD-3-Clause)" "$codecs/ogg/COPYING"
    append_third_party_notice "$output" "Vorbis (BSD-3-Clause)" "$codecs/vorbis/COPYING"
    append_third_party_notice "$output" "Opus (BSD-3-Clause)" "$codecs/opus/opus/COPYING"
    append_third_party_notice "$output" "opusfile (BSD-3-Clause)" "$codecs/opus/opusfile/COPYING"
    append_third_party_notice "$output" "libopusenc (BSD-3-Clause)" "$codecs/opus/libopusenc/COPYING"
    append_third_party_notice "$output" "zlib (Zlib)" "$modules/juce_core/zip/zlib/LICENSE"
    append_third_party_notice "$output" "libpng (libpng-2.0)" "$images/pnglib/LICENSE"
    # The bundled IJG libjpeg has no separate license file, so its terms come from the LEGAL ISSUES section of its README.
    append_third_party_notice_heading "$output" "libjpeg (IJG)"
    awk '/^LEGAL ISSUES$/ { found = 1 } /^REFERENCES$/ { found = 0 } found' "$images/jpglib/README" >> "$output"
    printf '\n' >> "$output"
    append_third_party_notice "$output" "libwebp (BSD-3-Clause)" "$images/libwebp/COPYING" "$images/libwebp/PATENTS"
    append_third_party_notice "$output" "HarfBuzz (MIT)" "$modules/juce_graphics/fonts/harfbuzz/COPYING"
    append_third_party_notice "$output" "SheenBidi (Apache-2.0)" "$modules/juce_graphics/unicode/sheenbidi/LICENSE"
    append_third_party_notice "$output" "lunasvg (MIT)" "$modules/juce_graphics/drawables/lunasvg/LICENSE"
    append_third_party_notice "$output" "plutovg (MIT)" "$modules/juce_graphics/drawables/lunasvg/plutovg/LICENSE"
}

# Appends the licenses of the Rust crates compiled into the given packages, generated with cargo-about.
# Each distinct license text appears once, followed by the crates that use it.
# The arguments are the output file and the manifest paths of the shipped crates.
append_rust_crate_notices() {
    local output="$1"
    shift
    require_rust_notice_tools
    local reports manifest index=0
    reports=$(mktemp -d)
    for manifest in "$@"; do
        cargo about -L error generate --locked --format json \
            --config "$REPO_ROOT/about.toml" \
            --manifest-path "$manifest" \
            --output-file "$reports/$index.json"
        index=$((index + 1))
    done
    jq --raw-output --slurp --arg rule "$THIRD_PARTY_NOTICES_RULE" '
        [.[].licenses[]]
        | group_by(.id + "\u0000" + .text)
        | map({
            name: .[0].name,
            id: .[0].id,
            text: .[0].text,
            crates: ([.[].used_by[].crate | "\(.name) \(.version)"] | unique)
        })
        | sort_by(.id, .crates[0])
        | .[]
        | "\($rule)\n\(.name) (\(.id))\nUsed by: \(.crates | join(", "))\n\($rule)\n\n\(.text | rtrimstr("\n"))\n\n"
    ' "$reports"/*.json >> "$output"
    rm -rf "$reports"
}

# Returns success when the tools that generate the Rust crate notices are installed.
has_rust_notice_tools() {
    command -v cargo-about > /dev/null && command -v jq > /dev/null
}

# Exits with installation instructions when the Rust crate notice tools are missing.
require_rust_notice_tools() {
    require_command cargo-about \
        "cargo-about is required for the third-party notices. Install it with: cargo install --locked cargo-about --features cli"
    require_command jq "jq is required for the third-party notices."
}

# Returns success when clang's --version output ($2) has the same LLVM major.minor as Rust's LLVM version ($1).
# The RealtimeSanitizer runtime interface is stable within a minor release,
# so independently updated nightly Rust and Homebrew LLVM patch releases stay compatible.
llvm_major_minor_matches() {
    local rust_llvm="$1"
    local clang_version="$2"
    local version_pattern='^([0-9]+)\.([0-9]+)'
    [[ "$rust_llvm" =~ $version_pattern ]] || return 1
    local rust_major="${BASH_REMATCH[1]}" rust_minor="${BASH_REMATCH[2]}"
    local clang_pattern='clang version ([0-9]+)\.([0-9]+)'
    [[ "$clang_version" =~ $clang_pattern ]] || return 1
    [ "${BASH_REMATCH[1]}" = "$rust_major" ] && [ "${BASH_REMATCH[2]}" = "$rust_minor" ]
}

# Exits with an error unless the value ($2) of the option ($1) is a positive integer.
require_positive_integer() {
    case "$2" in
        "" | *[!0-9]*)
            print_error_and_exit "$1 must be a positive integer."
            ;;
    esac
    if ! [ "$2" -gt 0 ] 2> /dev/null; then
        print_error_and_exit "$1 must be a positive integer."
    fi
}

# Sets FUZZ_JOB_OPTIONS to the libFuzzer options for fuzzing with the given number of jobs ($1).
# More than one job uses fork mode, told to stop at the first crash, timeout, or out-of-memory input,
# because fork mode otherwise ignores them and keeps fuzzing, which would hide the finding.
# The fuzz scripts that source this library read the variable.
# shellcheck disable=SC2034
set_fuzz_job_options() {
    FUZZ_JOB_OPTIONS=()
    if [ "$1" -gt 1 ]; then
        FUZZ_JOB_OPTIONS=("-fork=$1" -ignore_crashes=0 -ignore_timeouts=0 -ignore_ooms=0)
    fi
}

# Runs one libFuzzer command named $1, with its output also kept in the log file $2.
# $3 is the fuzzer executable, followed by its arguments.
# FUZZ_REPLAY_OPTIONS holds the options a replay of a finding needs, such as resource limits.
# A failure prints the ERROR, SUMMARY, and "Test unit written to" lines with the command that replays the input,
# and is added to FAILED_FUZZ_RUNS instead of exiting, so the remaining targets still run.
run_fuzz_command() {
    local run_name="$1"
    local log_file="$2"
    local fuzzer="$3"
    shift 3
    mkdir -p "$(dirname "$log_file")"
    local status=0
    "$fuzzer" "$@" 2>&1 | tee "$log_file" || status=$?
    # Fork mode exits with the raw wait status of the failed job, which the shell truncates to eight bits,
    # so a crash can end with status zero. A written test unit or a nonzero exit report is a failure too.
    if [ "$status" -eq 0 ] && grep -qE "Test unit written to|^INFO: exiting: [1-9]" "$log_file"; then
        status=1
    fi
    if [ "$status" -eq 0 ]; then
        return 0
    fi
    FAILED_FUZZ_RUNS+=("$run_name")
    print_error "$run_name failed with exit code $status, the full output is in $log_file:"
    grep -E "ERROR|SUMMARY|Test unit written to" "$log_file" >&2 || true
    local test_unit
    test_unit=$(sed -n 's/.*Test unit written to \(.*\)$/\1/p' "$log_file" | tail -n 1)
    if [ -n "$test_unit" ]; then
        print_yellow "Replay it from $PWD with: $fuzzer ${FUZZ_REPLAY_OPTIONS[*]} $test_unit"
    fi
}

# Exits nonzero with the list of failed fuzz runs when there were any.
finish_fuzz_runs() {
    if [ ${#FAILED_FUZZ_RUNS[@]} -gt 0 ]; then
        print_error_and_exit "Failed fuzz runs: ${FAILED_FUZZ_RUNS[*]}"
    fi
    print_green "Every fuzz run passed."
}

# Enable calling functions directly as arguments:
# ./common.sh print_green "hello"
# shellcheck disable=SC2128
if [ $# -gt 0 ] && [ "$0" = "$BASH_SOURCE" ]; then
    "$@"
fi
