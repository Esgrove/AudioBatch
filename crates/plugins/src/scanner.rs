//! Scanning folders for VST3 and CLAP plugins without loading plugin code in this process.
//!
//! Bundles that are unchanged since the last scan, and blacklisted ones, are skipped.
//! A VST3 bundle with a `moduleinfo.json` file is described from that file.
//! Every other bundle is loaded by a worker process, which is this executable started with `WORKER_FLAG`.
//! One worker serves the whole scan and is started again after it crashes or hangs.
//! A crash blacklists the bundle, so later scans skip it.
//! A bundle that takes longer than the timeout is skipped but not blacklisted,
//! because a copy-protected plugin may only have been waiting for a licensing prompt.
//! After a scan, plugins whose bundles are gone are removed, but only inside scanned folders that exist,
//! so plugins on a drive that is not mounted stay listed.
//!
//! The scan needs no crash log file, unlike scanners that load plugins in process:
//! this process never runs plugin code, so a crash cannot end the scan.

use std::ffi::OsString;
use std::fs::File;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError};
use vst3_host::read_module_info;

use crate::identity::PluginFormat;
use crate::library::{KnownPlugins, PluginDescription, bundle_modified_ms};
use crate::scan_protocol::{ScanReply, ScanRequest, WORKER_FLAG};

/// Longest time the worker may take to scan one bundle.
/// Generous, because a copy-protected plugin can show a licensing prompt while it is scanned.
pub const SCAN_TIMEOUT: Duration = Duration::from_secs(180);

/// Message for a scan that cannot start because another one holds the lock.
pub const SCAN_BUSY_MESSAGE: &str =
    "Another plugin scan is running, for example in the AudioBatch plugin manager. Try again once it has finished.";

/// How often a scan checks for cancellation while it waits for the worker.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The lock that only one scan at a time can hold, across processes.
/// It is released when dropped.
#[derive(Debug)]
pub struct ScanLock {
    /// The locked file.
    _file: File,
}

/// How to start the worker process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerCommand {
    /// The executable.
    pub program: PathBuf,
    /// Its arguments.
    pub arguments: Vec<OsString>,
    /// Extra environment variables.
    pub environment: Vec<(OsString, OsString)>,
}

/// The settings of a scan.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Folders to search for bundles.
    pub folders: Vec<PathBuf>,
    /// How to start the worker.
    pub worker: WorkerCommand,
    /// File that receives the worker's stderr, replaced at the start of each scan.
    pub worker_log: Option<PathBuf>,
    /// Longest time the worker may take for one bundle.
    pub timeout: Duration,
}

/// What a scan changed and which bundles it could not scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Plugins found for the first time.
    pub added: Vec<PluginDescription>,
    /// Plugins found again in a changed bundle.
    pub updated: Vec<PluginDescription>,
    /// Plugins removed because their bundle is gone or no longer contains them.
    pub removed: Vec<PluginDescription>,
    /// Bundles that crashed the worker and were blacklisted.
    pub crashed: Vec<PathBuf>,
    /// Bundles that took too long and were skipped.
    pub timed_out: Vec<PathBuf>,
    /// Bundles that contain no audio effects.
    pub no_plugins: Vec<PathBuf>,
    /// Bundles the worker could not load, with the reason it gave.
    pub failed: Vec<(PathBuf, String)>,
    /// Whether the scan was cancelled before it finished.
    pub cancelled: bool,
}

/// Progress of a scan.
#[derive(Debug, Clone, Copy)]
pub struct ScanProgress<'a> {
    /// Share of the bundles handled so far, between 0 and 1.
    pub fraction: f32,
    /// Position of the bundle being scanned among all bundles, starting from zero.
    pub index: usize,
    /// Number of bundles the scan goes through.
    pub total: usize,
    /// The bundle being scanned.
    pub bundle: &'a Path,
}

/// A running worker process.
struct WorkerProcess {
    /// The process.
    child: Child,
    /// Its stdin, for requests.
    stdin: ChildStdin,
    /// Replies read from its stdout.
    events: Receiver<WorkerEvent>,
}

/// What one request to a worker process ended with.
struct ScanAttempt {
    /// How the worker answered.
    outcome: WorkerOutcome,
    /// Whether the request was the first one of its worker process.
    first_request: bool,
}

/// Failures while acquiring the scan lock or starting its worker process.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// A scan data directory could not be created.
    #[error("{source}")]
    CreateDirectory {
        /// The directory needed by the scan.
        path: PathBuf,
        /// The file system failure.
        #[source]
        source: std::io::Error,
    },
    /// The lock file could not be opened.
    #[error("Could not open the plugin scan lock {}", path.display())]
    OpenLock {
        /// Location of the scan lock file.
        path: PathBuf,
        /// The file system failure.
        #[source]
        source: std::io::Error,
    },
    /// Locking failed for a reason other than contention.
    #[error("Could not lock {}", path.display())]
    Lock {
        /// Location of the scan lock file.
        path: PathBuf,
        /// The locking failure.
        #[source]
        source: std::io::Error,
    },
    /// The worker executable could not be located.
    #[error("Could not find the AudioBatch executable")]
    Executable(#[source] std::io::Error),
    /// A worker log handle could not be duplicated.
    #[error("{0}")]
    CloneLog(#[source] std::io::Error),
    /// The worker process could not be started.
    #[error("Could not start the plugin scan worker {}", program.display())]
    StartWorker {
        /// Executable that could not be started.
        program: PathBuf,
        /// The process creation failure.
        #[source]
        source: std::io::Error,
    },
    /// The child's standard streams were unavailable.
    #[error("Could not connect to the plugin scan worker")]
    ConnectWorker,
    /// The worker would not accept a request, even after restarting.
    #[error("The plugin scan worker stopped accepting requests")]
    WorkerClosed,
    /// The worker's log file could not be created.
    #[error("Could not create {}", path.display())]
    CreateLog {
        /// Location of the worker log.
        path: PathBuf,
        /// The file system failure.
        #[source]
        source: std::io::Error,
    },
}

/// What waiting for a worker reply ended with.
enum WorkerOutcome {
    /// The worker replied.
    Reply(ScanReply),
    /// The worker exited before replying.
    Crashed,
    /// The worker did not reply in time and was stopped.
    TimedOut,
    /// The scan was cancelled and the worker was stopped.
    Cancelled,
}

/// An event from the thread that reads the worker's stdout.
enum WorkerEvent {
    /// A reply line.
    Reply(ScanReply),
    /// The worker's stdout closed.
    Exited,
}

impl ScanLock {
    /// Takes the lock without waiting, returning `None` when another scan holds it.
    ///
    /// # Errors
    ///
    /// Returns an error when the lock file cannot be created.
    pub fn try_acquire(path: &Path) -> Result<Option<Self>, ScanError> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory).map_err(|source| ScanError::CreateDirectory {
                path: directory.to_path_buf(),
                source,
            })?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(|source| ScanError::OpenLock {
                path: path.to_path_buf(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(ScanError::Lock {
                path: path.to_path_buf(),
                source: error,
            }),
        }
    }
}

impl WorkerCommand {
    /// Returns the command that starts this executable as a worker.
    ///
    /// # Errors
    ///
    /// Returns an error when the path of this executable is unknown.
    pub fn current_executable() -> Result<Self, ScanError> {
        Ok(Self {
            program: std::env::current_exe().map_err(ScanError::Executable)?,
            arguments: vec![OsString::from(WORKER_FLAG)],
            environment: Vec::new(),
        })
    }
}

impl ScanOptions {
    /// Returns the options for scanning folders with this executable as the worker and the default timeout.
    ///
    /// # Errors
    ///
    /// Returns an error when the path of this executable is unknown.
    pub fn new(folders: Vec<PathBuf>, worker_log: Option<PathBuf>) -> Result<Self, ScanError> {
        Ok(Self {
            folders,
            worker: WorkerCommand::current_executable()?,
            worker_log,
            timeout: SCAN_TIMEOUT,
        })
    }
}

impl ScanReport {
    /// Returns a one-line summary of what changed and what could not be scanned,
    /// for example "Plugin scan finished: 3 added, 1 blacklisted after a crash".
    #[must_use]
    pub fn summary(&self) -> String {
        let counts = [
            (self.added.len(), "added"),
            (self.updated.len(), "updated"),
            (self.removed.len(), "removed"),
            (self.crashed.len(), "blacklisted after a crash"),
            (self.timed_out.len(), "timed out"),
            (self.no_plugins.len(), "without audio effects"),
            (self.failed.len(), "could not be loaded"),
        ];
        let parts: Vec<String> = counts
            .iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, label)| format!("{count} {label}"))
            .collect();
        let outcome = if self.cancelled {
            "Plugin scan cancelled"
        } else {
            "Plugin scan finished"
        };
        if parts.is_empty() {
            format!("{outcome}: no changes")
        } else {
            format!("{outcome}: {}", parts.join(", "))
        }
    }
}

impl WorkerProcess {
    /// Starts a worker, sending its stderr, and the lines of its stdout that are not replies, to `log` when given.
    fn start(command: &WorkerCommand, log: Option<&File>) -> Result<Self, ScanError> {
        let stderr = match log {
            Some(file) => Stdio::from(file.try_clone().map_err(ScanError::CloneLog)?),
            None => Stdio::null(),
        };
        let mut stdout_log = log.map(File::try_clone).transpose().map_err(ScanError::CloneLog)?;
        let mut child = Command::new(&command.program)
            .args(&command.arguments)
            .envs(command.environment.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .map_err(|source| ScanError::StartWorker {
                program: command.program.clone(),
                source,
            })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(ScanError::ConnectWorker);
        };
        let (sender, events) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            // Plugins may print anything to stdout while they load, including bytes that are not UTF-8,
            // so lines are read as bytes and only a read error of the pipe ends the loop.
            for line in BufReader::new(stdout).split(b'\n') {
                let Ok(line) = line else {
                    break;
                };
                let line = String::from_utf8_lossy(&line);
                match ScanReply::from_line(&line) {
                    Some(reply) => {
                        if sender.send(WorkerEvent::Reply(reply)).is_err() {
                            return;
                        }
                    }
                    None => {
                        if let Some(file) = stdout_log.as_mut() {
                            let _ = writeln!(file, "{}", line.trim_end_matches('\r'));
                        }
                    }
                }
            }
            let _ = sender.send(WorkerEvent::Exited);
        });
        Ok(Self { child, stdin, events })
    }

    /// Sends a request. Returns false when the worker no longer reads requests.
    fn send(&mut self, bundle: &Path, format: PluginFormat) -> bool {
        let request = ScanRequest {
            bundle: bundle.to_path_buf(),
            format,
        };
        let Ok(line) = serde_json::to_string(&request) else {
            return false;
        };
        writeln!(self.stdin, "{line}").and_then(|()| self.stdin.flush()).is_ok()
    }

    /// Waits for the reply to the last request.
    fn wait(&self, timeout: Duration, is_cancelled: &dyn Fn() -> bool) -> WorkerOutcome {
        let deadline = Instant::now() + timeout;
        loop {
            if is_cancelled() {
                return WorkerOutcome::Cancelled;
            }
            match self.events.recv_timeout(POLL_INTERVAL) {
                Ok(WorkerEvent::Reply(reply)) => return WorkerOutcome::Reply(reply),
                Ok(WorkerEvent::Exited) | Err(RecvTimeoutError::Disconnected) => return WorkerOutcome::Crashed,
                Err(RecvTimeoutError::Timeout) if Instant::now() >= deadline => return WorkerOutcome::TimedOut,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Drop for WorkerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Scans the folders for plugins and updates the known plugins.
///
/// The caller holds the scan lock from loading the known plugins until saving them,
/// so two scans cannot overwrite each other's results.
/// A cancelled scan keeps the results it has so far.
///
/// # Errors
///
/// Returns an error when the worker cannot be started.
pub fn scan_plugins(
    _lock: &ScanLock,
    known: &mut KnownPlugins,
    options: &ScanOptions,
    is_cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(ScanProgress<'_>),
) -> Result<ScanReport, ScanError> {
    let mut report = ScanReport::default();
    let log = match &options.worker_log {
        Some(path) => {
            if let Some(directory) = path.parent() {
                std::fs::create_dir_all(directory).map_err(|source| ScanError::CreateDirectory {
                    path: directory.to_path_buf(),
                    source,
                })?;
            }
            Some(File::create(path).map_err(|source| ScanError::CreateLog {
                path: path.clone(),
                source,
            })?)
        }
        None => None,
    };
    let bundles = discover_bundles(&options.folders);
    let mut worker: Option<WorkerProcess> = None;
    for (index, bundle) in bundles.iter().enumerate() {
        if is_cancelled() {
            report.cancelled = true;
            break;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "bundle counts are far below the f32 precision limit"
        )]
        let fraction = index as f32 / bundles.len() as f32;
        progress(ScanProgress {
            fraction,
            index,
            total: bundles.len(),
            bundle,
        });
        let format = if vst3_host::is_bundle_path(bundle) {
            PluginFormat::Vst3
        } else {
            PluginFormat::Clap
        };
        let modified = bundle_modified_ms(bundle);
        if known.is_blacklisted(bundle) || is_up_to_date(known, bundle, format, modified) {
            continue;
        }
        if let Some(classes) = (format == PluginFormat::Vst3)
            .then(|| read_module_info(bundle))
            .flatten()
        {
            let plugins: Vec<PluginDescription> = classes
                .iter()
                .filter(|class| class.is_audio_effect())
                .map(|class| PluginDescription::from_class(class, bundle, modified))
                .collect();
            if plugins.is_empty() {
                report.no_plugins.push(bundle.clone());
            }
            apply_results(known, &mut report, bundle, plugins);
            continue;
        }
        let outcome = scan_in_worker(&mut worker, options, log.as_ref(), bundle, format, is_cancelled)?;
        match outcome {
            WorkerOutcome::Reply(reply) => {
                apply_worker_reply(known, &mut report, bundle, format, modified, reply);
            }
            WorkerOutcome::Crashed => {
                apply_results(known, &mut report, bundle, Vec::new());
                known.blacklist.push(bundle.clone());
                report.crashed.push(bundle.clone());
            }
            WorkerOutcome::TimedOut => {
                report.timed_out.push(bundle.clone());
            }
            WorkerOutcome::Cancelled => {
                report.cancelled = true;
                break;
            }
        }
    }
    drop(worker);
    if !report.cancelled {
        remove_missing(known, &mut report, &options.folders);
    }
    known.sort();
    Ok(report)
}

/// Combines filesystem discovery without treating files inside either format's package as separate bundles.
fn discover_bundles(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut bundles = vst3_host::find_bundles(folders);
    bundles.extend(clap_host::discovery::find_bundles(folders));
    bundles.retain(|bundle| {
        !bundle
            .ancestors()
            .skip(1)
            .any(|parent| vst3_host::is_bundle_path(parent) || clap_host::discovery::is_clap_bundle(parent))
    });
    bundles.sort();
    bundles.dedup();
    bundles
}

/// Applies validated worker descriptions while keeping the requested path and namespace authoritative.
fn apply_worker_reply(
    known: &mut KnownPlugins,
    report: &mut ScanReport,
    bundle: &Path,
    format: PluginFormat,
    modified: i64,
    reply: ScanReply,
) {
    if reply
        .plugins
        .iter()
        .any(|plugin| plugin.format != format || plugin.class_id.validate_format(format).is_err())
    {
        report.failed.push((
            bundle.to_path_buf(),
            format!("The plugin scan worker returned an identity with the wrong format for {format}"),
        ));
        return;
    }
    let plugins: Vec<PluginDescription> = reply
        .plugins
        .into_iter()
        .map(|mut plugin| {
            plugin.bundle = bundle.to_path_buf();
            plugin.bundle_modified_ms = modified;
            plugin
        })
        .collect();
    if plugins.is_empty() {
        match reply.error {
            Some(error) => report.failed.push((bundle.to_path_buf(), error)),
            None => report.no_plugins.push(bundle.to_path_buf()),
        }
    }
    apply_results(known, report, bundle, plugins);
}

/// Returns true when the known plugins of a bundle were scanned from the bundle as it is now.
fn is_up_to_date(known: &KnownPlugins, bundle: &Path, format: PluginFormat, modified: i64) -> bool {
    let mut plugins = known.plugins.iter().filter(|plugin| plugin.bundle == bundle).peekable();
    plugins.peek().is_some()
        && plugins.all(|plugin| {
            plugin.bundle_modified_ms == modified
                && plugin.format == format
                && plugin.class_id.validate_format(format).is_ok()
        })
}

/// Scans a bundle in the worker and returns the outcome that the bundle itself is answerable for.
///
/// A plugin can bring its worker down after the reply for its bundle, which takes the next request with it.
/// A crash of a worker that already answered an earlier request therefore says nothing about this bundle,
/// so the bundle gets a second worker of its own, and only a crash of that one counts against it.
fn scan_in_worker(
    worker: &mut Option<WorkerProcess>,
    options: &ScanOptions,
    log: Option<&File>,
    bundle: &Path,
    format: PluginFormat,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<WorkerOutcome, ScanError> {
    let attempt = attempt_scan(worker, options, log, bundle, format, is_cancelled)?;
    if attempt.first_request || !matches!(attempt.outcome, WorkerOutcome::Crashed) {
        return Ok(attempt.outcome);
    }
    Ok(attempt_scan(worker, options, log, bundle, format, is_cancelled)?.outcome)
}

/// Sends a bundle to the worker, starting one when none runs, and waits for the outcome.
/// A worker that crashed, timed out, or was cancelled is dropped, so the next request starts a new one.
fn attempt_scan(
    worker: &mut Option<WorkerProcess>,
    options: &ScanOptions,
    log: Option<&File>,
    bundle: &Path,
    format: PluginFormat,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<ScanAttempt, ScanError> {
    for _ in 0..2 {
        let first_request = worker.is_none();
        let process = match worker {
            Some(process) => process,
            None => worker.insert(WorkerProcess::start(&options.worker, log)?),
        };
        if process.send(bundle, format) {
            let outcome = process.wait(options.timeout, is_cancelled);
            if !matches!(outcome, WorkerOutcome::Reply(_)) {
                *worker = None;
            }
            return Ok(ScanAttempt { outcome, first_request });
        }
        *worker = None;
    }
    Err(ScanError::WorkerClosed)
}

/// Replaces the known plugins of a bundle with the ones a scan found.
fn apply_results(known: &mut KnownPlugins, report: &mut ScanReport, bundle: &Path, plugins: Vec<PluginDescription>) {
    let (previous, kept): (Vec<PluginDescription>, Vec<PluginDescription>) = std::mem::take(&mut known.plugins)
        .into_iter()
        .partition(|plugin| plugin.bundle == bundle);
    known.plugins = kept;
    for plugin in &previous {
        if !plugins.iter().any(|found| found.class_id == plugin.class_id) {
            report.removed.push(plugin.clone());
        }
    }
    for plugin in plugins {
        if previous.iter().any(|old| old.class_id == plugin.class_id) {
            report.updated.push(plugin.clone());
        } else {
            report.added.push(plugin.clone());
        }
        known.plugins.push(plugin);
    }
}

/// Removes the plugins and blacklist entries of bundles that are gone from scanned folders that exist.
fn remove_missing(known: &mut KnownPlugins, report: &mut ScanReport, folders: &[PathBuf]) {
    let existing_folders: Vec<&PathBuf> = folders.iter().filter(|folder| folder.is_dir()).collect();
    let is_missing =
        |bundle: &Path| !bundle.exists() && existing_folders.iter().any(|folder| bundle.starts_with(folder));
    let (removed, kept): (Vec<PluginDescription>, Vec<PluginDescription>) = std::mem::take(&mut known.plugins)
        .into_iter()
        .partition(|plugin| is_missing(&plugin.bundle));
    known.plugins = kept;
    report.removed.extend(removed);
    known.blacklist.retain(|bundle| !is_missing(bundle));
}

#[cfg(test)]
mod test_scanner {
    use audiobatch_test_plugin::{Kind, create_bundle};
    use std::error::Error as _;
    use tempfile::TempDir;

    use super::*;

    /// Environment variable that makes the test plugin crash while it loads.
    const CRASH: &str = "AUDIOBATCH_TEST_PLUGIN_CRASH";

    /// Environment variable that makes the test plugin wait while it loads.
    const SLEEP: &str = "AUDIOBATCH_TEST_PLUGIN_SLEEP_MS";

    /// A plugin folder with one test plugin bundle and the scan files.
    struct Setup {
        /// Holds the plugin folder and the data files.
        directory: TempDir,
        /// The scanned folder.
        folder: PathBuf,
        /// The test plugin bundle.
        bundle: PathBuf,
    }

    impl Setup {
        /// Creates the folder with one bundle.
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("temporary folder");
            let folder = directory.path().join("plugins");
            std::fs::create_dir_all(&folder).expect("plugin folder");
            let bundle = create_bundle(&folder, "Effects").expect("test plugin bundle");
            Self {
                directory,
                folder,
                bundle,
            }
        }

        /// Scans the folder with extra worker environment variables and a timeout.
        fn scan_with(
            &self,
            known: &mut KnownPlugins,
            environment: &[(&str, &str)],
            timeout: Duration,
            cancel: bool,
        ) -> ScanReport {
            let worker = WorkerCommand {
                program: worker_path(),
                arguments: vec![OsString::from(WORKER_FLAG)],
                environment: environment
                    .iter()
                    .map(|(name, value)| (OsString::from(name), OsString::from(value)))
                    .collect(),
            };
            self.scan_with_worker(known, worker, timeout, cancel)
        }

        /// Scans the folder with the given worker command and a timeout.
        fn scan_with_worker(
            &self,
            known: &mut KnownPlugins,
            worker: WorkerCommand,
            timeout: Duration,
            cancel: bool,
        ) -> ScanReport {
            let lock = ScanLock::try_acquire(&self.directory.path().join("scan.lock"))
                .expect("lock file")
                .expect("no other scan");
            let options = ScanOptions {
                folders: vec![self.folder.clone()],
                worker,
                worker_log: Some(self.log_path()),
                timeout,
            };
            scan_plugins(&lock, known, &options, &|| cancel, &mut |_| {}).expect("scan runs")
        }

        /// Scans the folder with a shell script as the worker,
        /// which reads the request first so the scan can always send it.
        #[cfg(unix)]
        fn scan_with_script(&self, known: &mut KnownPlugins, script: &str) -> ScanReport {
            let worker = WorkerCommand {
                program: PathBuf::from("/bin/sh"),
                arguments: vec![OsString::from("-c"), OsString::from(format!("read request\n{script}"))],
                environment: Vec::new(),
            };
            self.scan_with_worker(known, worker, Duration::from_secs(20), false)
        }

        /// Returns the path of the worker log.
        fn log_path(&self) -> PathBuf {
            self.directory.path().join("worker.log")
        }

        /// Scans the folder with extra worker environment variables.
        fn scan(&self, known: &mut KnownPlugins, environment: &[(&str, &str)]) -> ScanReport {
            self.scan_with(known, environment, Duration::from_secs(20), false)
        }
    }

    /// Returns the one plugin library inside a test bundle.
    fn module_library(bundle: &Path) -> PathBuf {
        let files = |folder: &Path| -> Vec<PathBuf> {
            std::fs::read_dir(folder)
                .expect("bundle folder")
                .map(|entry| entry.expect("bundle entry").path())
                .collect()
        };
        files(&bundle.join("Contents"))
            .iter()
            .filter(|folder| folder.is_dir())
            .find_map(|folder| files(folder).into_iter().next())
            .expect("test plugin library")
    }

    /// Replaces a file inside a bundle, dated a minute after the bundle folder, whose own time stays as it was.
    fn replace_inside(bundle: &Path, file: &Path, contents: &[u8]) {
        let folder_time = || {
            std::fs::metadata(bundle)
                .and_then(|metadata| metadata.modified())
                .expect("bundle time")
        };
        let before = folder_time();
        let replacement = file.with_extension("new");
        std::fs::write(&replacement, contents).expect("replacement");
        File::options()
            .write(true)
            .open(&replacement)
            .and_then(|file| file.set_modified(before + Duration::from_mins(1)))
            .expect("time of the replacement");
        std::fs::rename(&replacement, file).expect("replaced file");
        assert_eq!(folder_time(), before);
    }

    /// Returns the path of the scan worker example, which Cargo builds with the tests of this crate.
    fn worker_path() -> PathBuf {
        example_path("scan_worker")
    }

    /// Returns the path of an example of this crate, which Cargo builds with its tests.
    fn example_path(example: &str) -> PathBuf {
        audiobatch_test_plugin::module_library_path()
            .expect("Cargo target examples path")
            .parent()
            .expect("examples folder")
            .join(format!("{example}{}", std::env::consts::EXE_SUFFIX))
    }

    /// Replaces the test bundle of a setup with plain CLAP files, which only the scripted worker can answer for,
    /// and returns their paths in the order of the names.
    fn scripted_bundles(setup: &Setup, names: &[&str]) -> Vec<PathBuf> {
        std::fs::remove_dir_all(&setup.bundle).expect("VST3 fixture removed");
        names
            .iter()
            .map(|name| {
                let bundle = setup.folder.join(format!("{name}.clap"));
                std::fs::write(&bundle, b"fixture answered by the scripted worker").expect("scripted fixture");
                bundle
            })
            .collect()
    }

    /// Scans the folder with the scripted worker of the `fake_scan_worker` example.
    fn scan_scripted(setup: &Setup, known: &mut KnownPlugins, environment: &[(&str, &str)]) -> ScanReport {
        let worker = WorkerCommand {
            program: example_path("fake_scan_worker"),
            arguments: Vec::new(),
            environment: environment
                .iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value)))
                .collect(),
        };
        setup.scan_with_worker(known, worker, Duration::from_secs(20), false)
    }

    #[test]
    fn a_missing_worker_preserves_its_program_and_io_cause() {
        let directory = tempfile::tempdir().expect("temporary folder");
        let command = WorkerCommand {
            program: directory.path().join("missing-worker"),
            arguments: Vec::new(),
            environment: Vec::new(),
        };
        let error = WorkerProcess::start(&command, None).err().expect("worker is missing");
        assert_eq!(
            error.to_string(),
            format!("Could not start the plugin scan worker {}", command.program.display())
        );
        assert!(matches!(&error, ScanError::StartWorker { program, .. } if program == &command.program));
        assert!(
            error
                .source()
                .and_then(|source| source.downcast_ref::<std::io::Error>())
                .is_some()
        );
    }

    #[test]
    fn discovery_keeps_both_formats_without_scanning_package_internals() {
        let directory = tempfile::tempdir().expect("temporary plugin folder");
        let vst3 = directory.path().join("Effect.vst3");
        let clap = directory.path().join("Effect.CLAP");
        std::fs::create_dir_all(vst3.join("Contents/Embedded.clap")).expect("VST3 package");
        std::fs::create_dir_all(clap.join("Contents/Embedded.vst3")).expect("CLAP package");
        let roots = vec![directory.path().to_path_buf(), vst3.clone(), clap.clone()];
        assert_eq!(discover_bundles(&roots), vec![clap, vst3]);
    }

    #[test]
    fn finds_every_plugin_and_skips_unchanged_bundles() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        let report = setup.scan(&mut known, &[]);
        let mut names: Vec<&str> = report.added.iter().map(|plugin| plugin.name.as_str()).collect();
        names.sort_unstable();
        let mut expected: Vec<&str> = Kind::ALL.iter().map(|kind| kind.name()).collect();
        expected.sort_unstable();
        assert_eq!(names, expected);
        assert!(report.crashed.is_empty() && report.timed_out.is_empty() && report.no_plugins.is_empty());
        let mono = known
            .plugins
            .iter()
            .find(|plugin| plugin.name == Kind::MonoOnly.name())
            .expect("mono plugin");
        assert_eq!(
            (mono.main_input_channels, mono.main_output_channels),
            (Some(1), Some(1))
        );
        assert_eq!(mono.bundle, setup.bundle);
        assert_eq!(mono.category, "Fx|Dynamics");

        let report = setup.scan(&mut known, &[(CRASH, "1")]);
        assert_eq!(report, ScanReport::default());
        assert_eq!(known.plugins.len(), Kind::ALL.len());
    }

    #[test]
    fn a_module_replaced_inside_its_bundle_is_scanned_again() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        setup.scan(&mut known, &[]);
        let library = module_library(&setup.bundle);
        let contents = std::fs::read(&library).expect("test plugin library");
        replace_inside(&setup.bundle, &library, &contents);
        let report = setup.scan(&mut known, &[]);
        assert_eq!(report.updated.len(), Kind::ALL.len());
        assert_eq!(setup.scan(&mut known, &[(CRASH, "1")]), ScanReport::default());
    }

    #[test]
    fn a_class_removed_from_a_bundle_disappears_with_the_next_scan() {
        let setup = Setup::new();
        let bundle = setup.folder.join("Described.vst3");
        let resources = bundle.join("Contents").join("Resources");
        std::fs::create_dir_all(&resources).expect("bundle folders");
        std::fs::remove_dir_all(&setup.bundle).expect("worker bundle removed");
        let class = |digit: char, name: &str| {
            let id = String::from(digit).repeat(32);
            format!(
                r#"{{ "CID": "{id}", "Category": "Audio Module Class", "Name": "{name}", "Sub Categories": ["Fx"] }}"#
            )
        };
        let [first, second] = [class('1', "Kept"), class('2', "Dropped")];
        let module_info = resources.join("moduleinfo.json");
        std::fs::write(&module_info, format!(r#"{{ "Classes": [{first}, {second}] }}"#)).expect("module info");
        let mut known = KnownPlugins::default();
        assert_eq!(setup.scan(&mut known, &[]).added.len(), 2);
        replace_inside(
            &bundle,
            &module_info,
            format!(r#"{{ "Classes": [{first}] }}"#).as_bytes(),
        );
        let report = setup.scan(&mut known, &[]);
        let names = |plugins: &[PluginDescription]| -> Vec<String> {
            plugins.iter().map(|plugin| plugin.name.clone()).collect()
        };
        assert_eq!(names(&report.removed), ["Dropped"]);
        assert_eq!(names(&report.updated), ["Kept"]);
        assert_eq!(names(&known.plugins), ["Kept"]);
        assert_eq!(setup.scan(&mut known, &[]), ScanReport::default());
    }

    #[test]
    fn a_crash_blacklists_the_bundle() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        let report = setup.scan(&mut known, &[(CRASH, "1")]);
        assert_eq!(report.crashed, vec![setup.bundle.clone()]);
        assert_eq!(known.blacklist, vec![setup.bundle.clone()]);
        assert_eq!(known.plugins, Vec::new());
        let report = setup.scan(&mut known, &[]);
        assert_eq!(report.added, Vec::new());
    }

    #[test]
    fn finds_clap_descriptors_and_skips_unchanged_bundles() {
        let setup = Setup::new();
        let clap_bundle =
            audiobatch_test_clap_plugin::create_bundle(&setup.folder, "ClapEffects").expect("CLAP test plugin bundle");
        let mut known = KnownPlugins::default();
        let report = setup.scan(&mut known, &[]);
        let clap_plugins: Vec<_> = report
            .added
            .iter()
            .filter(|plugin| plugin.bundle == clap_bundle)
            .collect();
        assert_ne!(clap_plugins, Vec::<&PluginDescription>::new());
        let effect = clap_plugins
            .iter()
            .find(|plugin| plugin.class_id.clap() == audiobatch_test_clap_plugin::PLUGIN_ID.to_str().ok())
            .expect("CLAP effect descriptor");
        assert_eq!(effect.name, "AudioBatch Test MS CLAP");
        assert_eq!(effect.vendor, "AudioBatch Tests");
        assert_eq!(effect.format, PluginFormat::Clap);
        assert_eq!(effect.class_id.vst3(), None);
        assert_eq!(effect.main_input_channels, Some(2));
        assert_eq!(effect.main_output_channels, Some(2));
        assert!(report.crashed.is_empty() && report.failed.is_empty());
        let report = setup.scan(&mut known, &[]);
        assert_eq!(report, ScanReport::default());
    }

    #[test]
    fn a_worker_that_dies_after_a_reply_does_not_blame_the_next_bundle() {
        let setup = Setup::new();
        let bundles = scripted_bundles(&setup, &["First", "Second", "Third"]);
        let mut known = KnownPlugins::default();
        // Each worker process answers one request and dies when it reads the next one.
        let report = scan_scripted(&setup, &mut known, &[("AUDIOBATCH_FAKE_WORKER_REQUESTS", "1")]);
        assert_eq!(report.crashed, Vec::<PathBuf>::new());
        assert_eq!(known.blacklist, Vec::<PathBuf>::new());
        let scanned: Vec<&PathBuf> = known.plugins.iter().map(|plugin| &plugin.bundle).collect();
        assert_eq!(scanned, bundles.iter().collect::<Vec<_>>());
    }

    #[test]
    fn a_bundle_that_brings_down_a_reused_worker_is_still_blacklisted() {
        let setup = Setup::new();
        let bundles = scripted_bundles(&setup, &["A-Good", "B-Crash", "C-Good"]);
        let mut known = KnownPlugins::default();
        let report = scan_scripted(&setup, &mut known, &[]);
        assert_eq!(report.crashed, vec![bundles[1].clone()]);
        assert_eq!(known.blacklist, vec![bundles[1].clone()]);
        let scanned: Vec<&PathBuf> = known.plugins.iter().map(|plugin| &plugin.bundle).collect();
        assert_eq!(scanned, vec![&bundles[0], &bundles[2]]);
    }

    #[cfg(unix)]
    #[test]
    fn a_clap_worker_crash_is_isolated_and_the_next_bundle_is_scanned() {
        let setup = Setup::new();
        std::fs::remove_dir_all(&setup.bundle).expect("VST3 fixture removed");
        let crashing = setup.folder.join("A-Crash.clap");
        let next = setup.folder.join("B-Next.clap");
        std::fs::write(&crashing, b"fixture selected by fake worker").expect("crashing fixture");
        std::fs::write(&next, b"fixture selected by fake worker").expect("next fixture");
        let mut known = KnownPlugins::default();
        let report = setup.scan_with_script(&mut known, r#"
case "$request" in
    *A-Crash.clap*) exit 1 ;;
esac
printf 'AUDIOBATCH-SCAN-REPLY {"plugins":[{"name":"Next","class_id":"org.example.next","format":"CLAP","bundle":"ignored.clap"}]}\n'
exec cat > /dev/null"#);
        assert_eq!(report.crashed, vec![crashing.clone()]);
        assert_eq!(known.blacklist, vec![crashing]);
        assert_eq!(report.added.len(), 1);
        assert_eq!(known.plugins.len(), 1);
        let effect = known.plugins.first().expect("surviving CLAP effect");
        assert_eq!(effect.bundle, next);
        assert_eq!(effect.class_id.clap(), Some("org.example.next"));
    }

    #[cfg(unix)]
    #[test]
    fn a_clap_bundle_ignores_vst3_module_info_and_keeps_all_factory_ids() {
        let setup = Setup::new();
        std::fs::remove_dir_all(&setup.bundle).expect("VST3 fixture removed");
        let bundle = setup.folder.join("Factory.clap");
        let resources = bundle.join("Contents/Resources");
        std::fs::create_dir_all(&resources).expect("CLAP fixture resources");
        std::fs::write(
            resources.join("moduleinfo.json"),
            r#"{
            "Classes":[{"CID":"07070707070707070707070707070707","Category":"Audio Module Class","Name":"Wrong"}]
        }"#,
        )
        .expect("VST3 metadata decoy");
        let mut known = KnownPlugins::default();
        let report = setup.scan_with_script(&mut known, r#"
case "$request" in
    *'"format":"CLAP"'*) ;;
    *) exit 1 ;;
esac
printf 'AUDIOBATCH-SCAN-REPLY {"plugins":[{"name":"One","class_id":"07070707070707070707070707070707","format":"CLAP","bundle":"ignored"},{"name":"Two","class_id":"org.example.two","format":"CLAP","bundle":"ignored"}]}\n'
exec cat > /dev/null"#);
        assert_eq!(report.added.len(), 2);
        assert!(report.crashed.is_empty() && report.failed.is_empty());
        assert!(
            known
                .plugins
                .iter()
                .all(|plugin| plugin.format == PluginFormat::Clap && plugin.bundle == bundle)
        );
        assert!(
            known
                .plugins
                .iter()
                .any(|plugin| plugin.class_id.clap() == Some("07070707070707070707070707070707"))
        );
        assert!(
            known
                .plugins
                .iter()
                .any(|plugin| plugin.class_id.clap() == Some("org.example.two"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_worker_reply_cannot_change_the_requested_format() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        let report = setup.scan_with_script(&mut known, r#"
printf 'AUDIOBATCH-SCAN-REPLY {"plugins":[{"name":"Wrong","class_id":"org.example.effect","format":"CLAP","bundle":"ignored"}]}\n'
exec cat > /dev/null"#);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(known.plugins, Vec::<PluginDescription>::new());
        assert_eq!(known.blacklist, Vec::<PathBuf>::new());
    }

    #[test]
    fn a_timeout_skips_the_bundle_without_blacklisting_it() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        let report = setup.scan_with(&mut known, &[(SLEEP, "5000")], Duration::from_millis(300), false);
        assert_eq!(report.timed_out, vec![setup.bundle.clone()]);
        assert_eq!(known.blacklist, Vec::<PathBuf>::new());
        assert_eq!(known.plugins, Vec::new());
    }

    #[test]
    fn a_busy_lock_refuses_a_second_scan() {
        let directory = tempfile::tempdir().expect("temporary folder");
        let path = directory.path().join("data").join("plugin-scan.lock");
        let first = ScanLock::try_acquire(&path).expect("lock file");
        assert!(first.is_some());
        assert!(ScanLock::try_acquire(&path).expect("lock file").is_none());
        drop(first);
        assert!(ScanLock::try_acquire(&path).expect("lock file").is_some());
    }

    #[test]
    fn missing_bundles_are_removed_only_inside_scanned_folders_that_exist() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        setup.scan(&mut known, &[]);
        let unmounted = PluginDescription {
            bundle: PathBuf::from("/Volumes/Unmounted/Plugins/Other.vst3"),
            ..known.plugins.first().expect("a plugin").clone()
        };
        known.plugins.push(unmounted.clone());
        known.blacklist.push(setup.folder.join("Gone.vst3"));
        std::fs::remove_dir_all(&setup.bundle).expect("bundle removed");
        let report = setup.scan(&mut known, &[]);
        assert_eq!(report.removed.len(), Kind::ALL.len());
        assert_eq!(known.plugins, vec![unmounted]);
        assert_eq!(known.blacklist, Vec::<PathBuf>::new());
    }

    #[test]
    fn module_info_is_read_without_the_worker_and_cancelling_stops_the_scan() {
        let setup = Setup::new();
        let described = setup.folder.join("Described.vst3");
        let resources = described.join("Contents").join("Resources");
        std::fs::create_dir_all(&resources).expect("bundle folders");
        let module_info = r#"{
            "Factory Info": { "Vendor": "Described Audio" },
            "Classes": [
                { "CID": "0123456789ABCDEF0123456789ABCDEF", "Category": "Audio Module Class",
                  "Name": "Described", "Sub Categories": ["Fx", "EQ"] }
            ]
        }"#;
        std::fs::write(resources.join("moduleinfo.json"), module_info).expect("module info");
        std::fs::remove_dir_all(&setup.bundle).expect("worker bundle removed");
        let mut known = KnownPlugins::default();
        let report = setup.scan(&mut known, &[(CRASH, "1")]);
        assert_eq!(report.added.len(), 1);
        let plugin = report.added.first().expect("described plugin");
        assert_eq!(
            (plugin.vendor.as_str(), plugin.category.as_str()),
            ("Described Audio", "Fx|EQ")
        );
        assert_eq!(plugin.main_input_channels, None);

        let mut fresh = KnownPlugins::default();
        let report = setup.scan_with(&mut fresh, &[], Duration::from_secs(20), true);
        assert!(report.cancelled);
        assert_eq!(fresh.plugins, Vec::new());
    }

    #[cfg(unix)]
    #[test]
    fn worker_output_around_the_reply_is_logged_and_ignored() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        let report = setup.scan_with_script(
            &mut known,
            r#"printf 'plugin noise\n\377\376 not text\n\n{"plugins": []}\n'
printf 'AUDIOBATCH-SCAN-REPLY {"plugins": [], "error": "Could not load"}\r\n'
exec cat > /dev/null"#,
        );
        assert_eq!(report.failed, vec![(setup.bundle.clone(), "Could not load".to_owned())]);
        assert!(report.crashed.is_empty() && known.blacklist.is_empty());
        let log = std::fs::read_to_string(setup.log_path()).expect("worker log");
        assert!(log.contains("plugin noise"), "{log}");
        assert!(log.contains("not text"), "{log}");
        assert!(log.contains(r#"{"plugins": []}"#), "{log}");
        assert!(!log.contains("AUDIOBATCH-SCAN-REPLY"), "{log}");
    }

    #[cfg(unix)]
    #[test]
    fn a_worker_that_exits_without_a_valid_reply_counts_as_a_crash() {
        for script in [
            "exit 0",
            "printf 'loading\\n'",
            r#"printf 'AUDIOBATCH-SCAN-REPLY {"plugins": [{"name": "Cut'"#,
            r#"printf 'AUDIOBATCH-SCAN-REPLY {"plugins": 5}\n'"#,
        ] {
            let setup = Setup::new();
            let mut known = KnownPlugins::default();
            let report = setup.scan_with_script(&mut known, script);
            assert_eq!(report.crashed, vec![setup.bundle.clone()], "{script}");
            assert_eq!(known.blacklist, vec![setup.bundle.clone()], "{script}");
            assert!(known.plugins.is_empty(), "{script}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_reply_at_the_end_of_the_output_without_a_line_break_is_read() {
        let setup = Setup::new();
        let mut known = KnownPlugins::default();
        let report = setup.scan_with_script(&mut known, "printf 'AUDIOBATCH-SCAN-REPLY {}'");
        assert_eq!(report.no_plugins, vec![setup.bundle.clone()]);
        assert!(report.crashed.is_empty() && known.blacklist.is_empty());
    }

    #[test]
    fn progress_counts_the_bundles_from_zero() {
        let setup = Setup::new();
        let second = create_bundle(&setup.folder, "Second").expect("second test plugin bundle");
        let mut known = KnownPlugins::default();
        known.blacklist.extend([setup.bundle.clone(), second]);
        let lock = ScanLock::try_acquire(&setup.directory.path().join("scan.lock"))
            .expect("lock file")
            .expect("no other scan");
        let options = ScanOptions {
            folders: vec![setup.folder],
            worker: WorkerCommand {
                program: worker_path(),
                arguments: vec![OsString::from(WORKER_FLAG)],
                environment: Vec::new(),
            },
            worker_log: None,
            timeout: Duration::from_secs(20),
        };
        let mut updates = Vec::new();
        scan_plugins(&lock, &mut known, &options, &|| false, &mut |update| {
            updates.push((update.index, update.total));
        })
        .expect("scan runs");
        assert_eq!(updates, vec![(0, 2), (1, 2)]);
    }

    #[test]
    fn the_summary_lists_only_what_happened() {
        assert_eq!(ScanReport::default().summary(), "Plugin scan finished: no changes");
        let report = ScanReport {
            crashed: vec![PathBuf::from("/Crash.vst3")],
            timed_out: vec![PathBuf::from("/Slow.vst3"), PathBuf::from("/Slower.vst3")],
            cancelled: true,
            ..ScanReport::default()
        };
        assert_eq!(
            report.summary(),
            "Plugin scan cancelled: 1 blacklisted after a crash, 2 timed out"
        );
    }
}
