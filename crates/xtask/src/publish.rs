//! Replaces installed files and bundles together, so that a failure leaves the previous installation in place.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, ensure};

/// One file or bundle to install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The built file or bundle.
    pub source: PathBuf,
    /// Its installed path.
    pub destination: PathBuf,
}

/// An item that is copied beside its destination, on the same volume, so that a rename can publish it.
struct Staged<'a> {
    /// The built file or bundle and its destination.
    item: &'a Item,
    /// Holds the new copy and the previous one. It is only deleted when neither is needed anymore.
    directory: Option<tempfile::TempDir>,
    /// Whether the destination can be the new copy.
    published: bool,
}

/// Why an installation failed.
#[derive(Debug)]
pub enum Failure {
    /// Nothing was changed, so another attempt with more rights is safe.
    Unchanged(anyhow::Error),
    /// Replacing had started. The error tells when something could not be restored.
    Changed(anyhow::Error),
}

impl<'a> Staged<'a> {
    /// Copies an item into a new directory beside its destination.
    fn new(item: &'a Item, verify: &dyn Fn(&Path) -> Result<()>) -> Result<Self> {
        let Item { source, destination } = item;
        ensure!(source.exists(), "Nothing to install at {}", source.display());
        ensure!(
            !destination.is_symlink(),
            "Refusing to replace a symbolic link: {}",
            destination.display()
        );
        let parent = destination.parent().context("An installed path has a directory")?;
        std::fs::create_dir_all(parent).with_context(|| format!("Failed to create {}", parent.display()))?;
        let directory = tempfile::Builder::new()
            .prefix(".install.")
            .tempdir_in(parent)
            .with_context(|| format!("Failed to write into {}", parent.display()))?;
        let staged = Self {
            item,
            directory: Some(directory),
            published: false,
        };
        let copy = staged.copy()?;
        copy_all(source, &copy)?;
        compare(source, &copy)?;
        verify(&copy)?;
        Ok(staged)
    }

    /// Returns a path in the staging directory.
    fn path(&self, name: impl AsRef<Path>) -> Result<PathBuf> {
        let directory = self.directory.as_ref().context("The staging directory is gone")?;
        Ok(directory.path().join(name))
    }

    /// Returns the path of the new copy.
    fn copy(&self) -> Result<PathBuf> {
        let name = self.item.destination.file_name();
        self.path(name.context("An installed path has a name")?)
    }

    /// Moves the previous installation away and the new copy into its place.
    fn publish(&mut self, verify: &dyn Fn(&Path) -> Result<()>) -> Result<()> {
        let Item { source, destination } = self.item;
        if destination.exists() {
            std::fs::rename(destination, self.path("previous")?).with_context(|| {
                format!(
                    "Failed to replace {}. Close every application that uses it",
                    destination.display()
                )
            })?;
        }
        self.published = true;
        std::fs::rename(self.copy()?, destination)
            .with_context(|| format!("Failed to install {}", destination.display()))?;
        compare(source, destination)?;
        verify(destination)
    }

    /// Deletes the previous installation, and returns its directory when that fails.
    fn finish(self) -> Option<PathBuf> {
        let directory = self.directory?;
        let path = directory.path().to_path_buf();
        directory.close().err().map(|_| path)
    }

    /// Puts the previous installation back. When that fails, its only copy stays in the staging directory.
    fn restore(&mut self) -> Result<()> {
        let destination = &self.item.destination;
        let previous = self.path("previous")?;
        let restored = (|| {
            if self.published && destination.exists() {
                remove_all(destination)?;
            }
            if previous.exists() {
                std::fs::rename(&previous, destination)?;
            }
            std::io::Result::Ok(())
        })();
        restored.map_err(|error| {
            if let Some(directory) = self.directory.take() {
                let _ = directory.keep();
            }
            anyhow!(
                "Failed to restore {}: {error}. The previous version is kept in {}",
                destination.display(),
                previous.display()
            )
        })
    }
}

impl From<Failure> for anyhow::Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unchanged(error) | Failure::Changed(error) => error,
        }
    }
}

/// Copies every item beside its destination and verifies the copies before it replaces the first one.
/// `verify` also checks each copy, such as its signature, before and after it is published.
///
/// # Errors
///
/// Returns whether the previous installation was touched. It is restored after a failure.
///
/// # Returns
///
/// The directories of previous versions that could not be deleted, because Windows keeps a file that is in use.
pub fn install(items: &[Item], verify: &dyn Fn(&Path) -> Result<()>) -> Result<Vec<PathBuf>, Failure> {
    let mut staged = Vec::new();
    for item in items {
        staged.push(Staged::new(item, verify).map_err(Failure::Unchanged)?);
    }
    let published = staged.iter_mut().try_for_each(|staged| staged.publish(verify));
    let Err(mut error) = published else {
        return Ok(staged.into_iter().filter_map(Staged::finish).collect());
    };
    for staged in staged.iter_mut().rev() {
        if let Err(recovery) = staged.restore() {
            error = anyhow!("{error:#}\n{recovery:#}");
        }
    }
    Err(Failure::Changed(error))
}

/// Returns whether the installed item has the same files with the same contents as the built one.
pub fn is_current(item: &Item) -> bool {
    compare(&item.source, &item.destination).is_ok()
}

/// Deletes a file or a directory.
fn remove_all(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Copies a file, or a directory with its symbolic links, which the signature of a bundle covers.
fn copy_all(source: &Path, destination: &Path) -> Result<()> {
    if source.is_symlink() {
        return copy_link(source, destination);
    }
    if !source.is_dir() {
        std::fs::copy(source, destination)
            .with_context(|| format!("Failed to copy {} to {}", source.display(), destination.display()))?;
        return Ok(());
    }
    std::fs::create_dir(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        copy_all(&entry.path(), &destination.join(entry.file_name()))?;
    }
    Ok(())
}

/// Copies a symbolic link, which only the bundles on macOS have.
#[cfg(unix)]
fn copy_link(source: &Path, destination: &Path) -> Result<()> {
    Ok(std::os::unix::fs::symlink(std::fs::read_link(source)?, destination)?)
}

/// Rejects a symbolic link, because no package on Windows has one.
#[cfg(not(unix))]
fn copy_link(source: &Path, _destination: &Path) -> Result<()> {
    anyhow::bail!("Unexpected symbolic link in a package: {}", source.display())
}

/// Requires the same files with the same contents.
fn compare(source: &Path, copy: &Path) -> Result<()> {
    let differs = || anyhow!("{} differs from {}", copy.display(), source.display());
    if source.is_symlink() {
        ensure!(
            copy.is_symlink() && std::fs::read_link(source)? == std::fs::read_link(copy)?,
            differs()
        );
        return Ok(());
    }
    if !source.is_dir() {
        ensure!(
            copy.is_file() && std::fs::read(source)? == std::fs::read(copy)?,
            differs()
        );
        return Ok(());
    }
    let names = |directory: &Path| -> Result<Vec<_>> {
        let mut names = std::fs::read_dir(directory)?
            .map(|entry| Ok(entry?.file_name()))
            .collect::<Result<Vec<_>>>()?;
        names.sort_unstable();
        Ok(names)
    };
    let entries = names(source)?;
    ensure!(copy.is_dir() && entries == names(copy)?, differs());
    entries
        .iter()
        .try_for_each(|name| compare(&source.join(name), &copy.join(name)))
}

#[cfg(test)]
mod test_install {
    use std::cell::Cell;
    use std::path::{Path, PathBuf};

    use anyhow::ensure;

    use super::{Failure, Item, install};

    /// Writes a small bundle whose binary has the given content.
    fn bundle(path: &Path, content: &str) {
        std::fs::create_dir_all(path.join("Contents")).expect("the directory is created");
        std::fs::write(path.join("Contents/binary"), content).expect("the file is written");
    }

    /// Returns the names in a directory.
    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(directory)
            .expect("the directory is readable")
            .map(|entry| {
                entry
                    .expect("the entry is readable")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort_unstable();
        names
    }

    /// Prepares two new items, of which the first replaces an installed one.
    fn items(root: &Path) -> [Item; 2] {
        let source = root.join("source");
        let installed = root.join("installed");
        bundle(&source.join("a.vst3"), "new");
        std::fs::write(source.join("b.clap"), "new").expect("the file is written");
        bundle(&installed.join("a.vst3"), "old");
        std::fs::write(installed.join("a.vst3/Contents/only-old"), "").expect("the file is written");
        ["a.vst3", "b.clap"].map(|name| Item {
            source: source.join(name),
            destination: installed.join(name),
        })
    }

    #[test]
    fn new_items_replace_the_old_ones_completely() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let items = items(root.path());
        install(&items, &|_| Ok(())).expect("the items are installed");
        let installed = root.path().join("installed");
        assert_eq!(names(&installed), ["a.vst3", "b.clap"]);
        assert_eq!(names(&installed.join("a.vst3/Contents")), ["binary"]);
        assert_eq!(
            std::fs::read_to_string(installed.join("a.vst3/Contents/binary")).expect("the file is readable"),
            "new"
        );
    }

    #[test]
    fn a_rejected_copy_leaves_the_installation_unchanged() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let items = items(root.path());
        let result = install(&items, &|path| {
            ensure!(path.extension().is_none_or(|extension| extension != "clap"), "rejected");
            Ok(())
        });
        assert!(matches!(result, Err(Failure::Unchanged(_))));
        assert_eq!(names(&root.path().join("installed")), ["a.vst3"]);
        assert_eq!(
            names(&root.path().join("installed/a.vst3/Contents")),
            ["binary", "only-old"]
        );
    }

    #[test]
    fn a_failure_while_replacing_restores_every_item() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let items = items(root.path());
        // The two staged copies pass, then the first published item, and the second one fails.
        let checks = Cell::new(0);
        let result = install(&items, &|_| {
            checks.set(checks.get() + 1);
            ensure!(checks.get() < 4, "rejected");
            Ok(())
        });
        assert!(matches!(result, Err(Failure::Changed(_))));
        let installed = root.path().join("installed");
        assert_eq!(names(&installed), ["a.vst3"]);
        assert_eq!(
            std::fs::read_to_string(installed.join("a.vst3/Contents/binary")).expect("the file is readable"),
            "old"
        );
    }

    #[test]
    fn a_missing_package_is_an_error_before_anything_changes() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let item = Item {
            source: PathBuf::from("missing"),
            destination: root.path().join("installed/a.vst3"),
        };
        assert!(matches!(install(&[item], &|_| Ok(())), Err(Failure::Unchanged(_))));
        assert_eq!(names(root.path()), Vec::<String>::new());
    }
}
