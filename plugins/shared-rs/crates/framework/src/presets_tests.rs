//! Tests of the preset library with injected folders, including conflicts, links, and malformed files.

#[cfg(target_os = "macos")]
use std::os::unix::fs::symlink;

use super::*;
use crate::test_schema::{CURRENT_LENGTH, FIRST_LENGTH, SCHEMA};

/// Uses a canonical temporary root so system temporary-directory aliases are not library symlink components.
fn isolated() -> (tempfile::TempDir, PresetLibrary) {
    let temporary = tempfile::tempdir().expect("temporary root");
    let path = temporary
        .path()
        .canonicalize()
        .expect("canonical temporary root")
        .join("Presets");
    (temporary, PresetLibrary::new(&SCHEMA, path))
}

/// Gives every sound value a finite independent off-grid value to catch codec rounding or omissions.
fn sound() -> SoundSnapshot {
    SoundSnapshot {
        values: (0..CURRENT_LENGTH)
            .map(|index| (index as f64 + 0.123_456_789) / 7.0)
            .collect(),
    }
}

/// Gives every sound value the same number.
fn uniform(value: f64) -> SoundSnapshot {
    SoundSnapshot {
        values: std::iter::repeat_n(value, CURRENT_LENGTH).collect(),
    }
}

/// Tests exact floating-point representation, including signed zero, rather than approximate equality.
fn assert_sound_bits(left: &SoundSnapshot, right: &SoundSnapshot) {
    assert!(
        left.values.has_same_bits(&right.values),
        "{left:?} differs from {right:?}"
    );
}

#[test]
fn construction_and_absent_listing_have_no_filesystem_side_effects() {
    let (_temporary, library) = isolated();
    assert!(!library.directory.exists());
    assert!(library.list().expect("absent listing").is_empty());
    assert!(library.reconnect(&fresh_identity()).expect("absent identity").is_none());
    assert!(!library.directory.exists());
    assert!(PresetLibrary::new(&SCHEMA, "relative").list().is_err());
}

#[test]
fn create_list_update_reconnect_export_import_and_delete_are_detached() {
    let (temporary, library) = isolated();
    let first_sound = sound();
    let first = library.create("Wide", first_sound).expect("create");
    assert!(valid_identity(&first.id));
    assert!(valid_identity(&first.revision));
    assert_ne!(first.id, first.revision);
    assert_sound_bits(&first.sound, &first_sound);
    let document: serde_json::Value = serde_json::from_slice(&first.fingerprint).expect("JSON");
    assert_eq!(document["version"], 3, "current version of the test schema");
    assert_eq!(document["plugin"], SCHEMA.bundle_id);
    assert!(document.get("path").is_none());
    assert!(document.get("comparison").is_none());
    assert_eq!(
        document["sound"]["values"].as_array().expect("values").len(),
        CURRENT_LENGTH
    );

    let second = library.create("alpha", uniform(0.0)).expect("second");
    let listed = library.list().expect("list");
    assert_eq!(
        listed.iter().map(|preset| preset.name.as_str()).collect::<Vec<_>>(),
        ["alpha", "Wide"]
    );
    let changed = uniform(0.375);
    let updated = library.update(&first, "Renamed", changed).expect("update");
    assert_eq!(updated.id, first.id);
    assert_eq!(updated.path, first.path);
    assert_ne!(updated.revision, first.revision);
    assert_sound_bits(&updated.sound, &changed);
    let connected = library.reconnect(&first.id).expect("reconnect").expect("found");
    assert_eq!(connected.revision, updated.revision);

    let export = temporary.path().canonicalize().expect("root").join("export.json");
    library.export(&updated, &export).expect("export");
    assert_eq!(fs::read(&export).expect("export bytes"), updated.fingerprint);
    assert_eq!(
        library.export(&updated, &export).expect_err("no overwrite").kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        library.import(&export).expect_err("duplicate import name").kind(),
        io::ErrorKind::AlreadyExists
    );
    let other = PresetLibrary::new(&SCHEMA, temporary.path().canonicalize().expect("root").join("Other"));
    let imported = other.import(&export).expect("import");
    assert_ne!(imported.id, updated.id);
    assert_ne!(imported.revision, updated.revision);
    assert_eq!(imported.name, updated.name);
    assert_sound_bits(&imported.sound, &changed);
    assert!(other.delete(&updated).is_err());
    library.delete(&updated).expect("delete");
    assert!(library.reconnect(&first.id).expect("missing").is_none());
    assert_eq!(
        library.list().expect("remaining").first().expect("second").id,
        second.id
    );
}

#[test]
fn stale_revisions_and_whitespace_only_rewrites_cannot_mutate_or_export() {
    let (temporary, library) = isolated();
    let first = library.create("Original", sound()).expect("create");
    let second = library
        .update(&first, "Original", first.sound)
        .expect("same-sound revision");
    assert_ne!(second.revision, first.revision);
    assert!(library.update(&first, "Stale", first.sound).is_err());
    assert!(library.delete(&first).is_err());
    let export = temporary.path().canonicalize().expect("root").join("stale.json");
    assert!(library.export(&first, &export).is_err());
    assert!(!export.exists());
    let mut rewritten = second.fingerprint.clone();
    rewritten.push(b'\n');
    fs::write(&second.path, &rewritten).expect("external whitespace rewrite");
    assert!(library.update(&second, "Stale", second.sound).is_err());
    assert!(library.delete(&second).is_err());
    assert!(library.export(&second, &export).is_err());
    assert_eq!(fs::read(&second.path).expect("unchanged bytes"), rewritten);
    let accepted = library.reconnect(&second.id).expect("reconnect").expect("found");
    assert_eq!(accepted.revision, second.revision);
    library.delete(&accepted).expect("explicit acceptance");
}

#[test]
fn invalid_names_and_nonfinite_or_out_of_domain_sound_do_not_create_storage() {
    let (_temporary, library) = isolated();
    for name in [
        "",
        " ",
        " leading",
        "trailing ",
        "bad/name",
        "bad\\name",
        "CON",
        "lpt1.txt",
        "NUL",
        "x.",
        "..",
        "x\n",
        SCHEMA.presets.lock_filename,
        ".test-plugin-preset-collision",
    ] {
        assert_eq!(
            library.create(name, sound()).expect_err(name).kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert!(library.create(&"x".repeat(121), sound()).is_err());
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 1.1] {
        assert!(library.create("Invalid", uniform(value)).is_err());
    }
    assert!(!library.directory.exists());
    assert!(library.reconnect("../../escape").is_err());
}

#[test]
fn name_collisions_and_tampered_selection_fields_are_rejected() {
    let (_temporary, library) = isolated();
    let first = library.create("Original", sound()).expect("first");
    assert_eq!(
        library.create("ORIGINAL", sound()).expect_err("duplicate").kind(),
        io::ErrorKind::AlreadyExists
    );
    let second = library.create("Second", sound()).expect("second");
    assert!(library.update(&second, "original", sound()).is_err());
    let renamed = library.update(&first, "ORIGINAL", sound()).expect("case-only rename");
    let mut tampered = renamed.clone();
    tampered.name = "Pretend".to_owned();
    assert!(library.delete(&tampered).is_err());
    tampered = renamed;
    tampered.sound = uniform(0.75);
    assert!(library.update(&tampered, "Pretend", sound()).is_err());
    assert_eq!(library.list().expect("intact").len(), 2);
}

#[test]
fn busy_libraries_fail_without_waiting_and_release_on_handle_drop() {
    let (_temporary, library) = isolated();
    let saved = library.create("Saved", sound()).expect("create");
    let lock = library.lock().expect("hold lock");
    let another = library.clone();
    for error in [
        another.list().expect_err("list busy"),
        another.create("New", sound()).expect_err("create busy"),
        another.update(&saved, "Updated", sound()).expect_err("update busy"),
        another.delete(&saved).expect_err("delete busy"),
        another.reconnect(&saved.id).expect_err("reconnect busy"),
    ] {
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
    let threaded = std::thread::spawn(move || another.list().expect_err("other thread busy").kind());
    assert_eq!(threaded.join().expect("thread"), io::ErrorKind::WouldBlock);
    drop(lock);
    library.delete(&saved).expect("released lock");
    assert!(library.directory.join(SCHEMA.presets.lock_filename).is_file());
}

#[test]
fn duplicated_descriptors_do_not_extend_guard_lock_ownership() {
    let (_temporary, library) = isolated();
    let saved = library.create("Saved", sound()).expect("create");
    let lock = library.lock().expect("hold lock");
    // A retained duplicate models the open file description inherited during a concurrent process spawn.
    let inherited = lock.file.try_clone().expect("duplicate locked file");
    assert_eq!(
        library.list().expect_err("guard still owns lock").kind(),
        io::ErrorKind::WouldBlock
    );
    drop(lock);
    library
        .delete(&saved)
        .expect("guard explicitly released lock despite retained descriptor");
    assert!(inherited.metadata().expect("retained descriptor stays open").is_file());
    drop(inherited);
}

/// The parent test starts this exact test in another process with an injected temporary library.
#[test]
fn subprocess_lock_probe() {
    let Some(directory) = std::env::var_os("PLUGIN_PRESET_LOCK_PROBE") else {
        return;
    };
    let library = PresetLibrary::new(&SCHEMA, PathBuf::from(directory));
    assert_eq!(
        library.list().expect_err("other process owns lock").kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn library_lock_is_shared_by_independent_processes() {
    let (_temporary, library) = isolated();
    library.create("Saved", sound()).expect("create");
    let _lock = library.lock().expect("parent owns lock");
    let mut child = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .arg("--exact")
        .arg("presets::tests::subprocess_lock_probe")
        .arg("--nocapture")
        .env("PLUGIN_PRESET_LOCK_PROBE", &library.directory)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run independent lock probe");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let completed = loop {
        if child.try_wait().expect("poll lock probe").is_some() {
            break true;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().expect("stop timed-out lock probe");
            break false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let output = child.wait_with_output().expect("collect lock probe");
    assert!(completed, "independent lock probe timed out");
    assert!(
        output.status.success(),
        "child failed: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn malformed_oversized_wrong_product_and_wrong_version_files_are_not_imported() {
    let (temporary, library) = isolated();
    let root = temporary.path().canonicalize().expect("root");
    let source = root.join("source.json");
    fs::write(&source, vec![b' '; MAXIMUM_PRESET_BYTES + 1]).expect("oversized");
    assert_eq!(
        library.import(&source).expect_err("size limit").kind(),
        io::ErrorKind::InvalidData
    );
    for bytes in [b"".as_slice(), b"not json", b"{}"] {
        fs::write(&source, bytes).expect("malformed");
        assert!(library.import(&source).is_err());
    }
    let origin = PresetLibrary::new(&SCHEMA, root.join("Origin"));
    let saved = origin.create("Source", sound()).expect("source");
    let base: serde_json::Value = serde_json::from_slice(&saved.fingerprint).expect("document");
    for (key, value) in [
        ("version", serde_json::json!(0)),
        ("version", serde_json::json!(SCHEMA.version() + 1)),
        ("plugin", serde_json::json!("com.example.other-plugin")),
        ("id", serde_json::json!("00000000000000000000000000000000")),
        ("revision", serde_json::json!("../unsafe")),
        ("unexpected", serde_json::json!(true)),
        ("name", serde_json::json!("CON")),
        ("sound", serde_json::json!({"values": [0.5]})),
        ("sound", serde_json::json!({"values": vec![2.0; FIRST_LENGTH]})),
        // A version-1 preset cannot carry settings of the second version.
        ("version", serde_json::json!(1)),
    ] {
        let mut document = base.clone();
        document[key] = value;
        fs::write(&source, serde_json::to_vec(&document).expect("encode bad document")).expect("write bad document");
        assert!(library.import(&source).is_err(), "accepted {key}");
    }
    assert!(!library.directory.exists());
}

/// Version-1 presets hold fewer values and import with the later controls at their defaults.
#[test]
fn older_presets_import_with_later_controls_at_their_defaults() {
    let (temporary, library) = isolated();
    let root = temporary.path().canonicalize().expect("root");
    let origin = PresetLibrary::new(&SCHEMA, root.join("Origin"));
    let saved = origin.create("Legacy", sound()).expect("source");
    let mut document: serde_json::Value = serde_json::from_slice(&saved.fingerprint).expect("document");
    let legacy: Vec<f64> = sound().values[..FIRST_LENGTH].to_vec();
    document["version"] = serde_json::json!(1);
    document["sound"] = serde_json::json!({"values": legacy});
    let source = root.join("legacy.json");
    fs::write(&source, serde_json::to_vec(&document).expect("encode")).expect("write");
    let imported = library.import(&source).expect("version-1 import");
    assert_eq!(imported.sound.values[..FIRST_LENGTH], legacy[..]);
    assert_eq!(
        imported.sound.values[FIRST_LENGTH..],
        SCHEMA.sound(&SCHEMA.defaults()).values[FIRST_LENGTH..]
    );
    let rewritten: serde_json::Value = serde_json::from_slice(&imported.fingerprint).expect("imported document");
    assert_eq!(rewritten["version"], SCHEMA.version());
}

#[test]
fn listing_reports_corruption_and_identity_filename_mismatches() {
    let (_temporary, library) = isolated();
    let saved = library.create("Saved", sound()).expect("create");
    let misplaced = library.directory.join("wrong.json");
    fs::rename(&saved.path, &misplaced).expect("external rename");
    assert_eq!(
        library.list().expect_err("mismatched filename").kind(),
        io::ErrorKind::InvalidData
    );
    fs::rename(&misplaced, &saved.path).expect("return file");
    fs::write(&saved.path, b"corrupt").expect("corrupt");
    assert_eq!(
        library.list().expect_err("malformed entry").kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&saved.path).expect("unchanged"), b"corrupt");
}

#[test]
fn atomic_commit_failure_preserves_saved_bytes_and_cleans_temporary_outputs() {
    let (_temporary, library) = isolated();
    let saved = library.create("Saved", sound()).expect("create");
    let error = atomic_write(&SCHEMA, &saved.path, b"replacement", true, || {
        Err(io::Error::other("conflict"))
    })
    .expect_err("pre-commit conflict");
    assert_eq!(error.to_string(), "conflict");
    assert_eq!(fs::read(&saved.path).expect("saved bytes"), saved.fingerprint);
    assert_eq!(fs::read_dir(&library.directory).expect("entries").count(), 2);

    let destination = library.directory.join("reserved.txt");
    let error = atomic_write(&SCHEMA, &destination, b"candidate", false, || {
        fs::write(&destination, b"winner")
    })
    .expect_err("noreplace race");
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&destination).expect("race winner"), b"winner");
    assert_eq!(fs::read_dir(&library.directory).expect("entries").count(), 3);
}

#[test]
fn reserved_outputs_and_directories_never_get_replaced() {
    let (temporary, library) = isolated();
    let saved = library.create("Saved", sound()).expect("create");
    let root = temporary.path().canonicalize().expect("root");
    let destination = root.join("Destination.JSON");
    fs::write(&destination, b"keep").expect("reserve output");
    assert_eq!(
        library
            .export(&saved, root.join("destination.json"))
            .expect_err("case collision")
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&destination).expect("preserved"), b"keep");
    let directory = root.join("directory.json");
    fs::create_dir(&directory).expect("directory");
    assert!(library.export(&saved, &directory).is_err());
    assert!(library.import(&directory).is_err());
    let missing_parent = root.join("absent").join("export.json");
    assert!(library.export(&saved, &missing_parent).is_err());
    assert!(!root.join("absent").exists());
    let locked = PresetLibrary::new(&SCHEMA, root.join("BadLock"));
    fs::create_dir(&locked.directory).expect("library");
    fs::create_dir(locked.directory.join(SCHEMA.presets.lock_filename)).expect("lock directory");
    assert!(locked.create("No", sound()).is_err());
}

#[test]
fn numeric_round_trip_keeps_all_accepted_bits_and_noop_updates_get_new_revisions() {
    let (_temporary, library) = isolated();
    let values = (0..CURRENT_LENGTH)
        .map(|index| match index % 5 {
            0 => -0.0,
            1 => f64::from_bits(1),
            2 => f64::from_bits(1.0_f64.to_bits() - 1),
            3 => 0.123_456_789_012_345_68,
            _ => 1.0,
        })
        .collect();
    let saved = library.create("Exact", SoundSnapshot { values }).expect("create");
    let listed = library.list().expect("list").pop().expect("saved");
    assert_sound_bits(&saved.sound, &listed.sound);
    let updated = library
        .update(&listed, &listed.name, listed.sound)
        .expect("no-op update");
    assert_ne!(updated.revision, listed.revision);
    assert_sound_bits(&updated.sound, &saved.sound);
}

#[cfg(target_os = "macos")]
#[test]
fn symlinked_directories_presets_locks_sources_and_destinations_are_rejected() {
    let (temporary, library) = isolated();
    let root = temporary.path().canonicalize().expect("root");
    let saved = library.create("Saved", sound()).expect("create");
    let alias = root.join("Alias");
    symlink(&library.directory, &alias).expect("directory link");
    assert!(PresetLibrary::new(&SCHEMA, &alias).list().is_err());
    assert!(
        PresetLibrary::new(&SCHEMA, alias.join("Child"))
            .create("No", sound())
            .is_err()
    );
    assert!(!library.directory.join("Child").exists());
    let source = root.join("source.json");
    symlink(&saved.path, &source).expect("source link");
    assert!(library.import(&source).is_err());
    let destination = root.join("destination.json");
    symlink(&saved.path, &destination).expect("destination link");
    assert!(library.export(&saved, &destination).is_err());
    let dangling = root.join("dangling.json");
    symlink(root.join("absent.json"), &dangling).expect("dangling link");
    assert!(library.export(&saved, &dangling).is_err());
    let external = root.join("external.json");
    fs::rename(&saved.path, &external).expect("move saved file");
    symlink(&external, &saved.path).expect("preset link");
    assert!(library.list().is_err());
    assert!(library.update(&saved, "No", sound()).is_err());
    assert!(library.delete(&saved).is_err());
    fs::remove_file(&saved.path).expect("remove preset link");
    fs::rename(&external, &saved.path).expect("restore saved file");
    fs::remove_file(library.directory.join(SCHEMA.presets.lock_filename)).expect("remove idle lock");
    symlink(&external, library.directory.join(SCHEMA.presets.lock_filename)).expect("lock link");
    assert!(library.list().is_err());
    assert!(library.delete(&saved).is_err());
    assert!(!external.exists());
    assert_eq!(fs::read(&saved.path).expect("original preserved"), saved.fingerprint);
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]

    /// Any valid sound, survives a preset save and list bit for bit,
    /// and any out-of-range value rejects the preset without creating the library.
    #[test]
    #[cfg_attr(miri, ignore = "property sweeps use the real filesystem natively")]
    fn arbitrary_preset_sounds_round_trip_and_invalid_values_are_rejected(
        values in proptest::collection::vec(0.0..=1.0_f64, CURRENT_LENGTH),
        index in 0..CURRENT_LENGTH,
        invalid in proptest::prop_oneof![-1.0e6..-1.0e-9_f64, 1.000_000_001..1.0e6_f64],
    ) {
        let (_temporary, library) = isolated();
        let sound = SoundSnapshot { values: values.into_iter().collect() };
        let mut rejected = sound;
        if let Some(value) = rejected.values.get_mut(index) {
            *value = invalid;
        }
        proptest::prop_assert!(library.create("Invalid", rejected).is_err());
        proptest::prop_assert!(!library.directory.exists());
        library.create("Property", sound).expect("valid preset");
        let listed = library.list().expect("list");
        let [preset] = listed.as_slice() else {
            return Err(proptest::test_runner::TestCaseError::fail("one preset"));
        };
        proptest::prop_assert!(preset.sound.values.has_same_bits(&sound.values));
    }
}
