#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Bump the ImageControl C++ plugin and ImageControl RS versions.
Each implementation keeps its own version, and each one is bumped from its current value.
Bump both by default, or only one with --cpp or --rust.
Default to a patch bump, and reset lower version components for a major or minor bump.
Refresh the image-control-plugin-rs package in the root Cargo.lock after a Rust bump,
without upgrading external dependencies.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -m | --major
        Bump the major version.

    -n | --minor
        Bump the minor version.

    -C | --cpp
        Bump only the C++ version in CMakeLists.txt.

    -r | --rust
        Bump only the Rust version in rust/crates/plugin/Cargo.toml.

    -c | --commit
        Stage the changed version files and commit them with an \"image-control: version X.X.X\" message.
        Create an annotated tag image-control-vX.X.X for the C++ version
        and image-control-rs-vX.X.X for the Rust version on that commit.
        Leave unrelated staged files out of the commit.
"

CMAKE_FILE="$REPO/CMakeLists.txt"
CARGO_FILE="$REPO/image-control/rust/crates/plugin/Cargo.toml"
RUST_PACKAGE="image-control-plugin-rs"

# Handle the options and help before checking tools or editing files.
parse_arguments() {
    local argument next_bump bump_selected=false
    BUMP="patch"
    CREATE_COMMIT=false
    BUMP_CPP=true
    BUMP_RUST=true
    local only_cpp=false only_rust=false
    for argument in "$@"; do
        case "$argument" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -c | --commit)
                CREATE_COMMIT=true
                continue
                ;;
            -C | --cpp)
                only_cpp=true
                continue
                ;;
            -r | --rust)
                only_rust=true
                continue
                ;;
            -m | --major)
                next_bump=major
                ;;
            -n | --minor)
                next_bump=minor
                ;;
            *)
                print_error_and_exit "Unknown argument: $argument. See --help."
                ;;
        esac
        if [ "$bump_selected" = true ]; then
            print_error_and_exit "Choose only one version bump option."
        fi
        BUMP=$next_bump
        bump_selected=true
    done
    if [ "$only_cpp" = true ] && [ "$only_rust" = true ]; then
        print_error_and_exit "Choose only one of --cpp and --rust, or neither to bump both."
    fi
    if [ "$only_cpp" = true ]; then
        BUMP_RUST=false
    elif [ "$only_rust" = true ]; then
        BUMP_CPP=false
    fi
}

# Bump the single project version declaration of one file and print the new version.
# Match only the project metadata, leaving dependency versions and documentation examples untouched.
bump_file_version() {
    local bump="$1"
    local path="$2"
    perl - "$bump" "$path" << 'PERL'
use strict;
use warnings;

my ($bump, $path) = @ARGV;
open my $input, '<', $path or die "Cannot read $path: $!\n";
my $content = do { local $/; <$input> };
close $input or die "Cannot close $path: $!\n";
my $pattern = $path =~ /Cargo\.toml$/
    ? qr/(^\[package\]\s*\r?\nname = "[^"]+"\s*\r?\nversion = ")([0-9]+\.[0-9]+\.[0-9]+)(")/m
    : qr/(^project\(\s*"[^"]+"\s+VERSION )([0-9]+\.[0-9]+\.[0-9]+)(\s)/m;
my @matches = $content =~ /$pattern/g;
@matches == 3 or die "Expected exactly one project version in $path\n";
my $current = $matches[1];

my ($major, $minor, $patch) = split /\./, $current;
if ($bump eq 'major') {
    ++$major;
    $minor = $patch = 0;
} elsif ($bump eq 'minor') {
    ++$minor;
    $patch = 0;
} else {
    ++$patch;
}
my $next = join '.', $major, $minor, $patch;
$content =~ s/$pattern/${1}${next}${3}/;
open my $output, '>', $path or die "Cannot write $path: $!\n";
print {$output} $content or die "Cannot write $path: $!\n";
close $output or die "Cannot close $path: $!\n";
print STDERR "Bumped $path: $current -> $next\n";
print $next;
PERL
}

# Commit only the changed version files and tag each bumped implementation.
commit_versions() {
    local version_files=() summary tags=()
    if [ "$BUMP_CPP" = true ]; then
        version_files+=(plugins/CMakeLists.txt)
        summary="version $CPP_VERSION"
        tags+=("image-control-v$CPP_VERSION")
    fi
    if [ "$BUMP_RUST" = true ]; then
        version_files+=(plugins/image-control/rust/crates/plugin/Cargo.toml Cargo.lock)
        if [ "$BUMP_CPP" = true ]; then
            summary="$summary, Rust version $RUST_VERSION"
        else
            summary="Rust version $RUST_VERSION"
        fi
        tags+=("image-control-rs-v$RUST_VERSION")
    fi
    cd "$REPO_ROOT"
    git add -- "${version_files[@]}"
    git commit --only -m "image-control: $summary" -- "${version_files[@]}"
    local tag
    for tag in "${tags[@]}"; do
        git tag -a "$tag" -m "image-control: $summary" HEAD
    done
}

# Update the selected declarations and the lockfile before optionally committing their explicit paths.
update_versions() {
    parse_arguments "$@"
    require_command perl
    if [ "$BUMP_RUST" = true ]; then
        require_command cargo
    fi
    if [ "$CREATE_COMMIT" = true ]; then
        require_command git
    fi
    if [ "$BUMP_CPP" = true ]; then
        CPP_VERSION=$(bump_file_version "$BUMP" "$CMAKE_FILE")
    fi
    if [ "$BUMP_RUST" = true ]; then
        RUST_VERSION=$(bump_file_version "$BUMP" "$CARGO_FILE")
        cd "$REPO_ROOT"
        if ! cargo update --package "$RUST_PACKAGE"; then
            print_error_and_exit "The Rust version was changed, but Cargo.lock could not be refreshed. Run cargo update --package $RUST_PACKAGE in the repository root."
        fi
    fi
    print_green "ImageControl versions updated."
    if [ "$CREATE_COMMIT" = true ]; then
        commit_versions
    fi
}

update_versions "$@"
