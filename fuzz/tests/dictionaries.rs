//! Checks that the libFuzzer dictionaries parse and that the CLI dictionary covers the whole command line.
//!
//! The CLI dictionary is shared with the C++ `CliArgumentsFuzzer`, whose options match the Rust CLI,
//! so a missing option means neither fuzzer proposes it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use audiobatch_cli::args::CliArgs;
use clap::CommandFactory as _;

/// Directory of the dictionaries shared with the C++ harnesses, beside their shared corpus.
const SHARED_DICTIONARIES: &str = "../cpp/audiobatch/tests/fuzz/dictionaries";

/// Directory of the dictionaries of the Rust-only targets.
const RUST_DICTIONARIES: &str = "dictionaries";

/// Returns the path of a dictionary directory relative to the fuzz crate.
fn directory(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

/// Returns the values of a libFuzzer dictionary, with its escapes decoded,
/// and panics on a line that is neither blank, a comment, nor a quoted entry.
fn dictionary_values(path: &Path) -> Vec<Vec<u8>> {
    let text = fs::read_to_string(path).expect("readable dictionary");
    let mut values = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let quoted = line
            .split_once('=')
            .map_or(line, |(name, value)| {
                assert!(
                    name.chars()
                        .all(|character| character.is_ascii_alphanumeric() || character == '_'),
                    "{}:{}: invalid entry name {name:?}",
                    path.display(),
                    index + 1
                );
                value
            })
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or_else(|| panic!("{}:{}: the value is not quoted", path.display(), index + 1));
        values.push(unescape(quoted).unwrap_or_else(|| panic!("{}:{}: invalid escape", path.display(), index + 1)));
    }
    values
}

/// Decodes the `\\`, `\"`, and `\xNN` escapes that libFuzzer dictionaries allow.
fn unescape(quoted: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut characters = quoted.bytes();
    while let Some(byte) = characters.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match characters.next()? {
            b'x' => {
                let high = char::from(characters.next()?).to_digit(16)?;
                let low = char::from(characters.next()?).to_digit(16)?;
                bytes.push(u8::try_from(high * 16 + low).ok()?);
            }
            escaped @ (b'\\' | b'"') => bytes.push(escaped),
            _ => return None,
        }
    }
    Some(bytes)
}

/// Returns every dictionary file in a directory.
fn dictionaries(relative: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(directory(relative))
        .expect("dictionary directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "dict"))
        .collect();
    paths.sort();
    paths
}

/// Collects the long options and subcommand names of a command and all its subcommands.
fn command_line_words(command: &clap::Command, words: &mut BTreeSet<String>) {
    for argument in command.get_arguments() {
        if let Some(long) = argument.get_long() {
            words.insert(format!("--{long}"));
        }
    }
    for subcommand in command.get_subcommands() {
        words.insert(subcommand.get_name().to_owned());
        command_line_words(subcommand, words);
    }
}

#[test]
fn every_dictionary_parses_and_has_entries() {
    let paths: Vec<_> = dictionaries(SHARED_DICTIONARIES)
        .into_iter()
        .chain(dictionaries(RUST_DICTIONARIES))
        .collect();
    assert!(paths.len() >= 4, "missing dictionaries in {paths:?}");
    for path in paths {
        assert!(
            !dictionary_values(&path).is_empty(),
            "{} has no entries",
            path.display()
        );
    }
}

#[test]
fn the_cli_dictionary_holds_every_long_option_and_subcommand() {
    let mut command = CliArgs::command();
    command.build();
    let mut words = BTreeSet::new();
    command_line_words(&command, &mut words);
    let values: BTreeSet<_> = dictionary_values(&directory(SHARED_DICTIONARIES).join("CliArgumentsFuzzer.dict"))
        .into_iter()
        .collect();
    let missing: Vec<_> = words
        .iter()
        .filter(|word| !values.contains(format!("{word}\n").as_bytes()))
        .collect();
    assert!(missing.is_empty(), "the CLI dictionary lacks {missing:?}");
}
