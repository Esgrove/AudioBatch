//! Versioned sound presets of one plugin with optimistic, exact-byte conflict checks.
//!
//! These synchronous operations allocate and access files. Call them only from a caller-owned non-audio worker,
//! never from a host state callback. The lock coordinates cooperating instances and processes without waiting.
//! Checks reject symlinks, but do not provide a sandbox against uncooperative processes replacing path components.

use std::collections::{HashSet, hash_map::RandomState};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::hash::BuildHasher;
use std::io::{self, Read, Write};
#[cfg(target_os = "macos")]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::schema::SoundSchema;
use crate::sound::{SoundSnapshot, valid_identity, valid_name};

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;

/// Limit both allocation and reads, including files that grow after their metadata is inspected.
const MAXIMUM_PRESET_BYTES: usize = 64 * 1024;
/// Adds process-local uniqueness without claiming cryptographic identity generation.
static IDENTITY_COUNTER: AtomicU64 = AtomicU64::new(1);

/// A detached accepted library revision. Keep the complete selection, not only its stable identity.
#[derive(Clone, Debug)]
pub struct UserPreset {
    /// Stable opaque identity, preserved by updates and independent of its display name.
    pub id: String,
    /// Portable display name, unique case-insensitively within the library.
    pub name: String,
    /// Fresh opaque revision for every successful save, including metadata-only changes.
    pub revision: String,
    /// Exact saved sound, without audition controls, editor settings, history, or comparison state.
    pub sound: SoundSnapshot,
    /// Exact original bytes make whitespace-only external changes conflict as well.
    fingerprint: Vec<u8>,
    /// Private binding prevents project provenance from granting filesystem mutation permission.
    path: PathBuf,
}

/// An injected library location of one plugin, retained without inspecting or creating anything at construction.
#[derive(Clone, Debug)]
pub struct PresetLibrary {
    /// Description of the plugin whose sounds the library holds.
    schema: &'static SoundSchema,
    /// Absolute directory used only by explicit filesystem operations.
    directory: PathBuf,
}

/// Owns a nonblocking library lock and explicitly releases it before closing the file.
/// A forked child can briefly inherit the open file description even when its descriptor is close-on-exec.
/// Unlocking explicitly prevents an inherited or duplicated descriptor from extending this guard's lock lifetime.
struct PresetLock {
    /// The locked regular file remains open until after explicit unlock.
    file: File,
}

/// Strict standalone JSON envelope, deliberately not a serialized host-state blob.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PresetDocument {
    /// Independent, explicit preset-format version.
    version: u32,
    /// Keeps the presets of other plugins and arbitrary JSON out of this format.
    plugin: String,
    /// Stable library identity, not a filename supplied by an imported document.
    id: String,
    /// Portable display name.
    name: String,
    /// Mutation identity used alongside the exact original bytes.
    revision: String,
    /// Normalized sound values in the stable order of the schema, as many as the version has.
    sound: SoundSnapshot,
}

impl PresetLibrary {
    /// Retains an injected directory without creating it or reading normal application storage.
    pub fn new(schema: &'static SoundSchema, path: impl Into<PathBuf>) -> Self {
        Self {
            schema,
            directory: path.into(),
        }
    }

    /// Returns validated presets sorted by case-insensitive name. An absent library remains absent.
    /// Invalid or ambiguous JSON entries fail explicitly rather than silently hiding a conflicting preset.
    ///
    /// # Errors
    ///
    /// Returns an error for a relative, linked, or non-directory library path, a busy or unusable lock,
    /// a read failure, and a malformed, misnamed, or duplicate preset entry.
    pub fn list(&self) -> io::Result<Vec<UserPreset>> {
        if !check_directory(&self.directory, false)? {
            return Ok(Vec::new());
        }
        let _lock = self.lock()?;
        self.scan()
    }

    /// Creates a new identity with an immutable identity-based filename, without overwriting any entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or reserved name, invalid sound values, an unusable library directory,
    /// a busy lock, an unreadable library, a duplicate name, or a failed write.
    pub fn create(&self, name: &str, sound: SoundSnapshot) -> io::Result<UserPreset> {
        validate_content(self.schema, name, &sound)?;
        check_directory(&self.directory, true)?;
        let _lock = self.lock()?;
        self.create_locked(name, &sound)
    }

    /// Atomically replaces only the exact accepted revision, preserving its stable identity and filename.
    /// Renaming and sound replacement form one mutation and always receive a fresh revision.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or reserved name, invalid sound values, a missing library, a busy lock,
    /// a selection that is foreign or changed on disk, a duplicate name, or a failed write.
    pub fn update(&self, selection: &UserPreset, name: &str, sound: SoundSnapshot) -> io::Result<UserPreset> {
        validate_content(self.schema, name, &sound)?;
        self.require_directory()?;
        let _lock = self.lock()?;
        self.accepted(selection)?;
        ensure_unique_name(&self.scan()?, name, Some(&selection.id))?;
        let document = PresetDocument {
            version: self.schema.version(),
            plugin: self.schema.bundle_id.to_owned(),
            id: selection.id.clone(),
            name: name.to_owned(),
            revision: fresh_identity(),
            sound,
        };
        let bytes = encode(&document)?;
        atomic_write(self.schema, &selection.path, &bytes, true, || {
            self.accepted(selection).map(|_| ())
        })?;
        Ok(document.into_selection(selection.path.clone(), bytes))
    }

    /// Deletes only the accepted saved revision. The caller owns confirmation and project metadata changes.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing library, a busy lock, a selection that is foreign or changed on disk,
    /// or a failed removal.
    pub fn delete(&self, selection: &UserPreset) -> io::Result<()> {
        self.require_directory()?;
        let _lock = self.lock()?;
        self.accepted(selection)?;
        fs::remove_file(&selection.path)
    }

    /// Explicitly accepts the current library revision for a project identity, without applying its sound.
    /// A missing identity returns `None`, while malformed identities and unreadable libraries are errors.
    ///
    /// # Errors
    ///
    /// Returns an error for a malformed identity and for every failure of listing the library.
    pub fn reconnect(&self, id: &str) -> io::Result<Option<UserPreset>> {
        if !valid_identity(id) {
            return Err(invalid_input("The preset identity is invalid"));
        }
        Ok(self.list()?.into_iter().find(|preset| preset.id == id))
    }

    /// Validates an external preset and saves its sound under a fresh local identity and revision.
    /// Import does not recall the sound, select the result, or preserve the source's mutation permission.
    ///
    /// # Errors
    ///
    /// Returns an error when the source is not a readable regular file of a valid preset,
    /// and for every failure of creating the local preset.
    pub fn import(&self, path: impl AsRef<Path>) -> io::Result<UserPreset> {
        let imported = read_preset(self.schema, path.as_ref())?;
        self.create(&imported.name, imported.sound)
    }

    /// Exports the accepted saved bytes, never current edits, without overwriting an existing destination.
    /// Export does not create destination directories and leaves the library revision unchanged.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing library, a busy lock, a selection that is foreign or changed on disk,
    /// an existing destination, or a failed write.
    pub fn export(&self, selection: &UserPreset, path: impl AsRef<Path>) -> io::Result<()> {
        self.require_directory()?;
        let _lock = self.lock()?;
        let saved = self.accepted(selection)?;
        atomic_write(self.schema, path.as_ref(), &saved.fingerprint, false, || {
            self.accepted(selection).map(|_| ())
        })
    }

    /// Chooses the storage that every format of the plugin shares, separate from the library of its C++ version.
    ///
    /// # Errors
    ///
    /// Returns a not-found error when the user application-data directory is unavailable.
    pub fn default_path(schema: &SoundSchema) -> io::Result<PathBuf> {
        dirs::data_dir()
            .map(|directory| directory.join("esgrove").join(schema.presets.folder).join("Presets"))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "The user application-data directory is unavailable",
                )
            })
    }

    /// Reports a missing library without creating directories during update, delete, or export.
    fn require_directory(&self) -> io::Result<()> {
        if check_directory(&self.directory, false)? {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "The preset library no longer exists",
            ))
        }
    }

    /// Acquires an exclusive cross-thread and cross-process lock, failing immediately when it is busy.
    /// The returned guard explicitly unlocks before closing. The persistent lock file is never removed.
    fn lock(&self) -> io::Result<PresetLock> {
        self.require_directory()?;
        let path = self.directory.join(self.schema.presets.lock_filename);
        check_regular_file_if_present(&path)?;
        let file = safe_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata_is_link(&metadata) || metadata_is_link(&fs::symlink_metadata(&path)?) {
            return Err(invalid_input("The preset library lock is not a regular file"));
        }
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::new(
                io::ErrorKind::WouldBlock,
                "The preset library is busy. Try the operation again",
            ),
            TryLockError::Error(error) => error,
        })?;
        Ok(PresetLock { file })
    }

    /// Enumerates only JSON files while holding the library lock, rejecting malformed and ambiguous entries.
    fn scan(&self) -> io::Result<Vec<UserPreset>> {
        let mut presets = Vec::new();
        let mut names = HashSet::new();
        let mut identities = HashSet::new();
        for entry in fs::read_dir(&self.directory)? {
            let path = entry?.path();
            if !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            let preset = read_preset(self.schema, &path)?;
            if path.file_name() != Some(std::ffi::OsStr::new(&format!("{}.json", preset.id))) {
                return Err(invalid_data("A preset filename does not match its stable identity"));
            }
            if !names.insert(preset.name.to_lowercase()) || !identities.insert(preset.id.clone()) {
                return Err(invalid_data(
                    "The preset library contains duplicate names or identities",
                ));
            }
            presets.push(preset);
        }
        presets.sort_by_cached_key(|preset| (preset.name.to_lowercase(), preset.id.clone()));
        Ok(presets)
    }

    /// Creates an entry while holding the lock, including case-insensitive filename collision checks.
    fn create_locked(&self, name: &str, sound: &SoundSnapshot) -> io::Result<UserPreset> {
        let presets = self.scan()?;
        ensure_unique_name(&presets, name, None)?;
        let document = PresetDocument {
            version: self.schema.version(),
            plugin: self.schema.bundle_id.to_owned(),
            id: fresh_identity(),
            name: name.to_owned(),
            revision: fresh_identity(),
            sound: *sound,
        };
        let path = self.directory.join(format!("{}.json", document.id));
        let bytes = encode(&document)?;
        atomic_write(self.schema, &path, &bytes, false, || check_filename_available(&path))?;
        Ok(document.into_selection(path, bytes))
    }

    /// Re-reads both content and private binding before granting permission to mutate or export a selection.
    fn accepted(&self, selection: &UserPreset) -> io::Result<UserPreset> {
        if !valid_identity(&selection.id)
            || selection.path != self.directory.join(format!("{}.json", selection.id))
            || selection.fingerprint.is_empty()
        {
            return Err(invalid_input("The selected preset does not belong to this library"));
        }
        let current = read_preset(self.schema, &selection.path)?;
        if current.id != selection.id
            || current.name != selection.name
            || current.revision != selection.revision
            || !current.sound.values.has_same_bits(&selection.sound.values)
            || current.fingerprint != selection.fingerprint
        {
            return Err(io::Error::other(
                "The selected preset changed. Refresh the library and select it again",
            ));
        }
        Ok(current)
    }
}

impl Drop for PresetLock {
    /// Releases the operating-system lock even if an unrelated child still retains an inherited descriptor.
    /// Destructors cannot report unlock errors. Closing the owned file remains the fallback release mechanism.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl PresetDocument {
    /// Detaches accepted file data from the codec without serializing paths or fingerprints into JSON.
    fn into_selection(self, path: PathBuf, fingerprint: Vec<u8>) -> UserPreset {
        UserPreset {
            id: self.id,
            name: self.name,
            revision: self.revision,
            sound: self.sound,
            fingerprint,
            path,
        }
    }
}

/// Checks that the document of an accepted preset file encodes to one that reads the same.
/// Returns whether the file was accepted.
#[cfg(feature = "fuzzing")]
pub fn check_document(schema: &SoundSchema, bytes: &[u8]) -> bool {
    let Ok(mut document) = decode(schema, bytes) else {
        return false;
    };
    // The decoded sound is complete, so it is written with the current version.
    document.version = schema.version();
    let encoded = encode(&document).expect("an accepted preset encodes");
    let decoded = decode(schema, &encoded).expect("an encoded preset reads");
    assert!(document.id == decoded.id && document.name == decoded.name && document.revision == decoded.revision);
    assert!(document.sound.values.has_same_bits(&decoded.sound.values));
    true
}

/// Validates every persisted value before creating a directory or temporary output.
fn validate_content(schema: &SoundSchema, name: &str, sound: &SoundSnapshot) -> io::Result<()> {
    if !valid_name(name)
        || name.eq_ignore_ascii_case(schema.presets.lock_filename)
        || name.to_ascii_lowercase().starts_with(schema.presets.temporary_prefix)
    {
        return Err(invalid_input("The preset name is invalid or reserved"));
    }
    if schema.sound_lengths.last() != Some(&sound.values.len()) || !sound.values.is_valid() {
        return Err(invalid_input("The preset sound contains invalid normalized values"));
    }
    Ok(())
}

/// Rejects Unicode-lowercased name collisions, including case-only duplicates on case-sensitive volumes.
fn ensure_unique_name(presets: &[UserPreset], name: &str, except_id: Option<&str>) -> io::Result<()> {
    let folded = name.to_lowercase();
    if presets
        .iter()
        .any(|preset| Some(preset.id.as_str()) != except_id && preset.name.to_lowercase() == folded)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "A preset with this name already exists",
        ));
    }
    Ok(())
}

/// Generates opaque nonzero 128-bit identities using two independently seeded standard-library hashers.
/// These are randomized uniqueness tokens, not standard UUIDs or security capabilities.
fn fresh_identity() -> String {
    let sequence = IDENTITY_COUNTER.fetch_add(1, Ordering::Relaxed);
    loop {
        let first = RandomState::new().hash_one((std::process::id(), sequence, 0_u8));
        let second = RandomState::new().hash_one((std::process::id(), sequence, 1_u8));
        let identity = format!("{first:016x}{second:016x}");
        if valid_identity(&identity) {
            return identity;
        }
    }
}

/// Encodes one bounded standalone document without including any library binding or host-state data.
fn encode(document: &PresetDocument) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(document).map_err(invalid_data)?;
    bytes.push(b'\n');
    if bytes.len() > MAXIMUM_PRESET_BYTES {
        return Err(invalid_data("The preset exceeds the 64 KiB size limit"));
    }
    Ok(bytes)
}

/// Opens and reads at most the format limit plus one byte, rejecting links, directories, and oversized files.
fn read_preset(schema: &SoundSchema, path: &Path) -> io::Result<UserPreset> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid_input("The preset path has no parent directory"))?;
    if !check_directory(parent, false)? {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "The preset directory does not exist",
        ));
    }
    let metadata = fs::symlink_metadata(path)?;
    if metadata_is_link(&metadata) || !metadata.is_file() {
        return Err(invalid_input(
            "The preset must be a regular file, not a directory or symbolic link",
        ));
    }
    let file = safe_options().read(true).open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata_is_link(&metadata) {
        return Err(invalid_input("The preset is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAXIMUM_PRESET_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    let document = decode(schema, &bytes)?;
    Ok(document.into_selection(path.to_path_buf(), bytes))
}

/// Validates the bytes of a preset file, and completes the sound of an older version.
fn decode(schema: &SoundSchema, bytes: &[u8]) -> io::Result<PresetDocument> {
    if bytes.is_empty() || bytes.len() > MAXIMUM_PRESET_BYTES {
        return Err(invalid_data("The preset is empty or exceeds the 64 KiB size limit"));
    }
    let mut document: PresetDocument = serde_json::from_slice(bytes).map_err(invalid_data)?;
    if document.plugin != schema.bundle_id || !valid_identity(&document.id) || !valid_identity(&document.revision) {
        return Err(invalid_data("The preset format or identity is invalid"));
    }
    document.sound = schema
        .complete_sound(document.sound, document.version)
        .map_err(|_| invalid_data("The preset version or its sound is invalid"))?;
    validate_content(schema, &document.name, &document.sound).map_err(invalid_data)?;
    Ok(document)
}

/// Checks each explicit directory component before using or creating it, never following a symbolic link.
/// Absolute normalized paths avoid working-directory changes and ambiguous private selection bindings.
fn check_directory(path: &Path, create: bool) -> io::Result<bool> {
    if !path.is_absolute() {
        return Err(invalid_input("The preset directory must be an absolute path"));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::CurDir | Component::ParentDir))
    {
        return Err(invalid_input(
            "The preset directory must not contain relative components",
        ));
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                current.push(component);
                continue;
            }
            Component::Normal(_) => current.push(component),
            Component::CurDir | Component::ParentDir => {
                return Err(invalid_input(
                    "The preset directory must not contain relative components",
                ));
            }
        }
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata_is_link(&metadata) || !metadata.is_dir() {
                    return Err(invalid_input(
                        "A preset directory component is a symbolic link or is not a directory",
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && create => {
                match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
                let metadata = fs::symlink_metadata(&current)?;
                if metadata_is_link(&metadata) || !metadata.is_dir() {
                    return Err(invalid_input("The created preset directory is not a regular directory"));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// Rejects existing non-files before opening a persistent lock or staging an output.
fn check_regular_file_if_present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata_is_link(&metadata) || !metadata.is_file() => Err(invalid_input(
            "The file path is a symbolic link, directory, or another non-regular file",
        )),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Reserves case-insensitive output basenames even on case-sensitive volumes and for non-preset entries.
fn check_filename_available(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid_input("The output path has no parent directory"))?;
    let filename = path
        .file_name()
        .ok_or_else(|| invalid_input("The output path has no filename"))?;
    for entry in fs::read_dir(parent)? {
        if entry?.file_name().eq_ignore_ascii_case(filename) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The destination filename already exists",
            ));
        }
    }
    Ok(())
}

/// Stages a fully flushed regular file in the destination directory and commits with atomic persistence.
/// The final callback rechecks an accepted revision immediately before replacement. New outputs never overwrite.
fn atomic_write(
    schema: &SoundSchema,
    path: &Path,
    bytes: &[u8],
    replace: bool,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid_input("The output path has no parent directory"))?;
    if !check_directory(parent, false)? {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "The destination directory does not exist",
        ));
    }
    let exists = check_regular_file_if_present(path)?;
    if !replace && exists {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "The destination already exists",
        ));
    }
    if replace && !exists {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "The selected preset no longer exists",
        ));
    }
    if !replace {
        check_filename_available(path)?;
    }
    let mut temporary = tempfile::Builder::new()
        .prefix(schema.presets.temporary_prefix)
        .tempfile_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;
    before_commit()?;
    if replace {
        temporary.persist(path).map_err(|error| error.error)?;
    } else {
        temporary.persist_noclobber(path).map_err(|error| error.error)?;
    }
    Ok(())
}

/// Rejects Windows reparse points, including directory junctions, as well as ordinary symbolic links.
fn metadata_is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

/// Opens final components without following links on supported platforms.
/// Windows handles also deny delete-sharing, keeping the persistent lock object stable while it is held.
fn safe_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        const O_NOFOLLOW: i32 = 0x100;
        options.custom_flags(O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_WRITE: u32 = 2;
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    options
}

/// Gives invalid caller input a stable error kind without exposing codec-specific error types to the editor.
fn invalid_input(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Distinguishes malformed stored content from invalid caller input and ordinary filesystem errors.
fn invalid_data(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
