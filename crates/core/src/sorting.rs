//! Sorting of analysis records and natural string ordering.
//!
//! Failed records always sort after successful ones, regardless of the requested key,
//! and the other columns break ties, so the order is the same on every run.

use std::cmp::Ordering;
use std::str::FromStr;

use crate::record::AnalysisRecord;

/// Available sort keys for the CLI output and in-memory result lists.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortMode {
    /// Sample peak magnitude.
    #[default]
    Peak,
    /// File name.
    Name,
    /// Full path.
    Path,
    /// Integrated loudness.
    Loudness,
}

impl FromStr for SortMode {
    type Err = String;

    /// Parses a sort mode name case-insensitively, accepting "loudness" as an alias for "lufs".
    /// Surrounding whitespace is not trimmed, matching every other option value.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "peak" => Ok(Self::Peak),
            "lufs" | "loudness" => Ok(Self::Loudness),
            "name" => Ok(Self::Name),
            "path" => Ok(Self::Path),
            _ => Err(String::from(
                "Sort mode must be one of: peak, lufs, loudness, name, path",
            )),
        }
    }
}

/// Sorts records by the requested key and direction, with failed records last.
pub fn sort_records(records: &mut [AnalysisRecord], mode: SortMode, ascending: bool) {
    records.sort_by(|first, second| {
        first.has_error().cmp(&second.has_error()).then_with(|| {
            let ordering = compare_by_mode(first, second, mode);
            if ascending { ordering } else { ordering.reverse() }
        })
    });
}

/// Orders two records ascending by the sort key, with the other columns breaking ties.
/// Floating point values are ordered exactly with `total_cmp`, which is transitive as sorting requires.
#[must_use]
pub fn compare_by_mode(first: &AnalysisRecord, second: &AnalysisRecord, mode: SortMode) -> Ordering {
    let by_name = || compare_natural(&first.file_name, &second.file_name);
    let by_path = || compare_natural(&first.path.to_string_lossy(), &second.path.to_string_lossy());
    let by_loudness = || first.integrated_lufs.total_cmp(&second.integrated_lufs);
    let by_peak = || first.overall_peak.abs().total_cmp(&second.overall_peak.abs());
    match mode {
        SortMode::Name => by_name().then_with(by_path),
        SortMode::Path => by_path().then_with(by_name),
        SortMode::Loudness => by_loudness().then_with(by_peak).then_with(by_name),
        SortMode::Peak => by_peak().then_with(by_loudness).then_with(by_name),
    }
}

/// Compares two names in natural order, ignoring case, so "track 2" sorts before "Track 10".
///
/// Path separators sort first, then spaces and punctuation, digits, and letters.
/// Names that differ only in case are ordered by their code points, so only identical names compare equal.
/// The C++ application follows the same rules, which `fixtures/natural_order.tsv` lists for both.
#[must_use]
pub fn compare_natural(first: &str, second: &str) -> Ordering {
    let mut first_remaining = first;
    let mut second_remaining = second;
    loop {
        match (first_remaining.chars().next(), second_remaining.chars().next()) {
            (None, None) => return first.cmp(second),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(first_char), Some(second_char)) => {
                if first_char.is_ascii_digit() && second_char.is_ascii_digit() {
                    let first_number = take_digits(&mut first_remaining);
                    let second_number = take_digits(&mut second_remaining);
                    let ordering = compare_digit_runs(first_number, second_number);
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                } else {
                    let ordering = character_rank(first_char)
                        .cmp(&character_rank(second_char))
                        .then_with(|| lowercase(first_char).cmp(&lowercase(second_char)));
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                    first_remaining = first_remaining.split_at(first_char.len_utf8()).1;
                    second_remaining = second_remaining.split_at(second_char.len_utf8()).1;
                }
            }
        }
    }
}

/// Returns the group a character sorts in, whatever its code point is.
/// Separators come first, so that a folder stays together before its neighbors with longer names,
/// and spaces and ASCII punctuation come before digits and letters.
const fn character_rank(character: char) -> u8 {
    match character {
        '/' | '\\' => 0,
        _ if character.is_ascii() && !character.is_ascii_alphanumeric() => 1,
        _ => 2,
    }
}

/// Returns the lowercase form of a letter as one character, or the character itself when it has none.
///
/// Unicode writes the lowercase form of the dotted capital I as an i and a combining dot.
/// Only the i is kept, so every letter compares as one character, and that letter is an i in another case,
/// as in the C++ application.
fn lowercase(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

/// Borrows the leading ASCII digit run and advances the remaining string on a UTF-8 boundary.
fn take_digits<'a>(text: &mut &'a str) -> &'a str {
    let count = text.as_bytes().iter().take_while(|byte| byte.is_ascii_digit()).count();
    let (digits, remaining) = text.split_at(count);
    *text = remaining;
    digits
}

/// Compares two runs of digits by numeric value without parsing, so long runs cannot overflow.
fn compare_digit_runs(first: &str, second: &str) -> Ordering {
    let first_trimmed = first.trim_start_matches('0');
    let second_trimmed = second.trim_start_matches('0');
    first_trimmed
        .len()
        .cmp(&second_trimmed.len())
        .then_with(|| first_trimmed.cmp(second_trimmed))
        .then_with(|| first.len().cmp(&second.len()))
}

#[cfg(test)]
mod test_natural_order {
    use super::*;

    #[test]
    fn numbers_compare_by_value() {
        assert_eq!(compare_natural("track 2", "track 10"), Ordering::Less);
        assert_eq!(compare_natural("track 10", "track 2"), Ordering::Greater);
    }

    #[test]
    fn case_is_ignored() {
        assert_eq!(compare_natural("Alpha", "beta"), Ordering::Less);
        assert_eq!(compare_natural("alpha", "Beta"), Ordering::Less);
    }

    #[test]
    fn prefixes_sort_first() {
        assert_eq!(compare_natural("track", "track 1"), Ordering::Less);
        assert_eq!(compare_natural("", "a"), Ordering::Less);
    }

    #[test]
    fn long_digit_runs_do_not_overflow() {
        assert_eq!(
            compare_natural("a99999999999999999999999", "a100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn digit_boundaries_and_leading_zeros_keep_their_tie_breaks() {
        for (first, second) in [
            ("track 0", "track 00"),
            ("track 2a", "track 02a"),
            ("track 02", "track 002"),
            ("track 2a", "track 2b"),
            ("track 2", "track 2a"),
            ("track 9 mix 2", "track 9 mix 10"),
        ] {
            assert_eq!(compare_natural(first, second), Ordering::Less, "{first} vs {second}");
            assert_eq!(compare_natural(second, first), Ordering::Greater, "{second} vs {first}");
            assert_eq!(compare_natural(first, first), Ordering::Equal);
        }
    }

    #[test]
    fn shared_pairs_are_in_order() {
        let table =
            std::fs::read_to_string(test_fixtures::fixture("natural_order.tsv")).expect("reads the shared pairs");
        let mut cases = 0;
        for line in table.lines().filter(|line| !line.starts_with('#')) {
            let (first, second) = line.split_once('\t').expect("a pair of names");
            assert_eq!(compare_natural(first, second), Ordering::Less, "{first} vs {second}");
            assert_eq!(compare_natural(second, first), Ordering::Greater, "{second} vs {first}");
            cases += 1;
        }
        assert!(cases >= 40, "the shared table covers every rule");
    }

    #[test]
    fn unicode_case_and_equal_folded_names_keep_original_string_order() {
        for (first, second, expected) in [
            ("Ä2", "ä10", Ordering::Less),
            ("İ2", "i10", Ordering::Less),
            ("İ", "i", "İ".cmp("i")),
            ("Ä2", "ä2", "Ä2".cmp("ä2")),
            ("Track 2", "track 2", "Track 2".cmp("track 2")),
        ] {
            assert_eq!(compare_natural(first, second), expected, "{first} vs {second}");
            assert_eq!(compare_natural(second, first), expected.reverse());
        }
    }
}

#[cfg(test)]
mod test_sort_records {
    use super::*;

    use crate::record::AnalysisStatus;

    /// Returns a record with the name, sample peak, integrated loudness, and status.
    fn record(name: &str, peak: f32, loudness: f64, status: AnalysisStatus) -> AnalysisRecord {
        AnalysisRecord {
            path: format!("/music/{name}").into(),
            file_name: name.to_string(),
            overall_peak: peak,
            integrated_lufs: loudness,
            status,
            ..Default::default()
        }
    }

    /// Returns the file names of the records, in order.
    fn names(records: &[AnalysisRecord]) -> Vec<&str> {
        records.iter().map(|record| record.file_name.as_str()).collect()
    }

    #[test]
    fn failed_records_sort_last_in_both_directions() {
        let mut records = vec![
            record("failed.wav", 0.0, -1000.0, AnalysisStatus::Failed),
            record("loud.wav", -0.9, -8.0, AnalysisStatus::Analyzed),
            record("quiet.wav", 0.1, -20.0, AnalysisStatus::Cached),
        ];
        sort_records(&mut records, SortMode::Peak, true);
        assert_eq!(names(&records), ["quiet.wav", "loud.wav", "failed.wav"]);
        sort_records(&mut records, SortMode::Peak, false);
        assert_eq!(names(&records), ["loud.wav", "quiet.wav", "failed.wav"]);
    }

    #[test]
    fn loudness_sort_uses_integrated_loudness() {
        let mut records = vec![
            record("b.wav", 0.5, -10.0, AnalysisStatus::Analyzed),
            record("a.wav", 0.5, -20.0, AnalysisStatus::Analyzed),
        ];
        sort_records(&mut records, SortMode::Loudness, true);
        assert_eq!(names(&records), ["a.wav", "b.wav"]);
    }

    #[test]
    fn name_sort_is_natural() {
        let mut records = vec![
            record("track 10.wav", 0.5, -10.0, AnalysisStatus::Analyzed),
            record("track 2.wav", 0.5, -10.0, AnalysisStatus::Analyzed),
        ];
        sort_records(&mut records, SortMode::Name, true);
        assert_eq!(names(&records), ["track 2.wav", "track 10.wav"]);
    }

    #[test]
    fn path_breaks_equal_names_and_name_breaks_equal_levels() {
        let mut first = record("same.wav", 0.5, -20.0, AnalysisStatus::Analyzed);
        let mut second = first.clone();
        first.path = "/music/folder 10/same.wav".into();
        second.path = "/music/folder 2/same.wav".into();
        for mode in [SortMode::Name, SortMode::Path] {
            assert_eq!(compare_by_mode(&first, &second, mode), Ordering::Greater);
        }
        let named = record("a.wav", -0.5, -20.0, AnalysisStatus::Analyzed);
        for mode in [SortMode::Peak, SortMode::Loudness] {
            assert_eq!(compare_by_mode(&named, &first, mode), Ordering::Less);
        }
    }

    #[test]
    fn sort_mode_parses_aliases() {
        assert_eq!("LUFS".parse::<SortMode>(), Ok(SortMode::Loudness));
        assert_eq!("loudness".parse::<SortMode>(), Ok(SortMode::Loudness));
        assert_eq!("path".parse::<SortMode>(), Ok(SortMode::Path));
        assert!("size".parse::<SortMode>().is_err());
        assert!(" peak".parse::<SortMode>().is_err());
    }
}

#[cfg(test)]
mod test_order_properties {
    use std::cmp::Ordering;
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::*;
    use crate::AnalysisStatus;
    use crate::test_helpers::proptest_config;

    /// Records with names that mix case, digit runs and leading zeros, levels with ties, and some failures.
    /// The file size holds the original position, which no sort key reads.
    fn records() -> impl Strategy<Value = Vec<AnalysisRecord>> {
        prop::collection::vec(
            (
                "[aAbBäÄiIİ]{0,2}[0-9]{0,3}[ _.~:-]?[aB0-9]{0,2}",
                "[a-c/\\\\ !2]{0,4}",
                prop_oneof![Just(0.5_f32), Just(-0.5), -1.0_f32..1.0],
                prop_oneof![Just(-14.0), Just(-70.0), -60.0..0.0_f64],
                prop::bool::weighted(0.2),
            ),
            0..24,
        )
        .prop_map(|fields| {
            fields
                .into_iter()
                .enumerate()
                .map(|(index, (name, folder, peak, loudness, failed))| AnalysisRecord {
                    path: PathBuf::from(format!("{folder}/{name}")),
                    file_name: name,
                    overall_peak: peak,
                    integrated_lufs: loudness,
                    status: if failed {
                        AnalysisStatus::Failed
                    } else {
                        AnalysisStatus::Analyzed
                    },
                    file_size: index as u64,
                    ..AnalysisRecord::default()
                })
                .collect()
        })
    }

    /// Every sort mode, so each property covers every column.
    fn modes() -> impl Strategy<Value = SortMode> {
        prop_oneof![
            Just(SortMode::Name),
            Just(SortMode::Path),
            Just(SortMode::Loudness),
            Just(SortMode::Peak),
        ]
    }

    proptest! {
        #![proptest_config(proptest_config())]

        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn comparison_is_a_total_order(records in records(), mode in modes()) {
            for first in &records {
                prop_assert_eq!(compare_by_mode(first, first, mode), Ordering::Equal);
                for second in &records {
                    let forward = compare_by_mode(first, second, mode);
                    prop_assert_eq!(forward, compare_by_mode(second, first, mode).reverse());
                    for third in &records {
                        if forward != Ordering::Greater && compare_by_mode(second, third, mode) != Ordering::Greater {
                            prop_assert_ne!(compare_by_mode(first, third, mode), Ordering::Greater);
                        }
                    }
                }
            }
        }

        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn sorting_is_ordered_and_stable(mut records in records(), mode in modes(), ascending in any::<bool>()) {
            sort_records(&mut records, mode, ascending);
            for pair in records.windows(2) {
                let [first, second] = pair else { continue };
                prop_assert!(first.has_error() <= second.has_error());
                if first.has_error() != second.has_error() {
                    continue;
                }
                let ordering = compare_by_mode(first, second, mode);
                let ordering = if ascending { ordering } else { ordering.reverse() };
                prop_assert_ne!(ordering, Ordering::Greater);
                if ordering == Ordering::Equal {
                    prop_assert!(first.file_size < second.file_size, "equal records keep their order");
                }
            }
        }
    }
}
