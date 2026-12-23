#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/../common.sh"

USAGE="Usage: $0 [OPTIONS] [CLI...]

Install the shell completions of the installed audiobatch and audiobatch-rs CLIs, or only of the given ones.
A CLI is a name in path, or a path. cargo xtask install runs this for the CLIs that it installs.
The completions are installed for the shells of the platform:
  - Windows: bash and powershell
  - macOS:   zsh

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -s | --silent
        Only print the result summary, without the setup notes of each shell.

    -v | --verbose
        Display commands being executed.
"

# Parses the options and the CLIs.
parse_arguments() {
    SILENT=false
    CLIS=()
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help) print_usage_and_exit 0 ;;
            -s | --silent) SILENT=true ;;
            -v | --verbose) set -x ;;
            -*)
                print_error "Unknown option: $1"
                print_usage_and_exit
                ;;
            *) CLIS+=("$1") ;;
        esac
        shift
    done
}

# Finds the installed CLIs without building them.
find_installed_clis() {
    local name
    for name in audiobatch audiobatch-rs; do
        if command -v "$name" > /dev/null 2>&1; then
            CLIS+=("$name")
        elif [ -x "$HOME/.local/bin/$name" ]; then
            CLIS+=("$HOME/.local/bin/$name")
        fi
    done
    if [ ${#CLIS[@]} -eq 0 ]; then
        print_error_and_exit "No installed CLI found in path or ~/.local/bin. Run install.sh first."
    fi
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

# Installs the completions that each CLI generates.
install_completions() {
    parse_arguments "$@"
    if [ ${#CLIS[@]} -eq 0 ]; then
        find_installed_clis
    fi
    local cli
    for cli in "${CLIS[@]}"; do
        require_command "$cli"
        install_shell_completions "$cli" "$SILENT"
    done
}

install_completions "$@"
