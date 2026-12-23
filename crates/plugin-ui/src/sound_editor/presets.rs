//! Preset callout state and its file worker, independent of the audio callback.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};

use plugin_shared_framework::{EditorBinding, EditorShutdown, PresetLibrary, SoundSchema, SoundSnapshot, UserPreset};

/// One filesystem completion carries the editor and sound selection identities checked before applying it.
pub(super) struct Completion {
    pub(super) generation: u64,
    pub(super) epoch: u64,
    pub(super) slot: usize,
    pub(super) local_revision: u64,
    pub(super) result: Result<Outcome, String>,
}

/// Detached inputs of one file operation, captured from the project on the UI thread.
pub(super) struct Request {
    /// Host restore generation the operation belongs to.
    pub(super) generation: u64,
    /// Active comparison slot whose library preset the operation uses.
    pub(super) slot: usize,
    /// Local edits of the sound finished before the operation began.
    pub(super) local_revision: u64,
    /// Sound that a save stores.
    pub(super) sound: SoundSnapshot,
    /// Preset identity of the slot, which a reconnect looks up in the library.
    pub(super) identity: Option<String>,
}

/// State of the preset callout and its file worker, which never enters saved projects.
pub struct PresetEditor {
    /// Schema that names the library and validates its sounds.
    schema: &'static SoundSchema,
    /// Whether the callout is open.
    pub shown: bool,
    /// Name for the next save or rename.
    pub name: String,
    /// Path for the next import or export.
    pub path: String,
    /// Presets of the latest listing.
    pub entries: Vec<UserPreset>,
    /// Library preset selected in each comparison slot.
    pub(super) bound: [Option<UserPreset>; 2],
    /// Explanation of the latest failure.
    pub error: Option<String>,
    /// File operation that waits for a confirmation.
    pub confirmation: Option<Action>,
    /// Host adapter whose close boundary ends the file work.
    binding: Rc<dyn EditorBinding>,
    /// Identity of the current project and selection, which completions must still match.
    pub(super) epoch: u64,
    /// Completion channel of the running operation.
    pub(super) receiver: Option<Receiver<Completion>>,
    /// Ownership of the worker thread, shared with the binding.
    pub(super) worker: EditorShutdown,
}

/// Preset file operations of the callout. None runs from a host state callback or audio processing.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    /// Lists the library.
    Refresh,
    /// Reads the selected preset again and recalls it.
    Load,
    /// Stores the sound in the selected preset.
    Save,
    /// Stores the sound in a new preset.
    SaveAs,
    /// Renames the selected preset.
    Rename,
    /// Deletes the selected preset.
    Delete,
    /// Copies a preset file into the library.
    Import,
    /// Copies the selected preset to a file.
    Export,
    /// Finds the slot's preset in the library again after a project recall.
    Reconnect,
}

/// Metadata-only results do not accidentally recall sound or replace a project baseline on reconnect.
pub(super) enum Outcome {
    Listed(Vec<UserPreset>),
    Loaded(UserPreset),
    Saved(UserPreset),
    Renamed(UserPreset),
    Reconnected(UserPreset),
    Imported,
    Deleted,
    Exported,
}

impl Drop for PresetEditor {
    /// Retires file work before the editor's code can unload. No task depends on a later UI callback.
    fn drop(&mut self) {
        self.shutdown().shutdown();
    }
}

impl PresetEditor {
    /// Starts closed and idle, and registers the worker with the binding's close boundary.
    pub(super) fn new(schema: &'static SoundSchema, binding: Rc<dyn EditorBinding>) -> Self {
        let editor = Self {
            schema,
            shown: false,
            name: String::new(),
            path: String::new(),
            entries: Vec::new(),
            bound: [None, None],
            error: None,
            confirmation: None,
            binding,
            epoch: 0,
            receiver: None,
            worker: EditorShutdown::default(),
        };
        editor.binding.register_shutdown(editor.shutdown());
        editor
    }

    /// Gives native removal independent join ownership even if Iced retains or is polling the program state.
    pub(super) fn shutdown(&self) -> EditorShutdown {
        self.worker.clone()
    }

    /// Invalidates transient library permission after project recall without reading any file.
    pub(super) fn invalidate(&mut self) {
        self.bound = [None, None];
        self.confirmation = None;
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Reports one in-flight operation without blocking the editor's event loop.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.receiver.is_some()
    }

    /// Polls worker completion without notifications, callbacks, or ownership on the audio thread.
    pub(super) fn poll(&mut self) -> Option<Completion> {
        let completion = match self.receiver.as_ref()?.try_recv() {
            Ok(completion) => completion,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                self.worker.finish();
                self.error = Some("The preset worker stopped before completing the operation".into());
                return None;
            }
        };
        self.receiver = None;
        self.worker.finish();
        Some(completion)
    }

    /// Runs filesystem work with detached values. Completion publication is checked by the editor owner.
    pub(super) fn start(&mut self, action: Action, request: Request) {
        if self.busy() || self.worker.is_closed() || !self.binding.is_open() {
            return;
        }
        let Request {
            generation,
            slot,
            local_revision,
            sound,
            identity,
        } = request;
        let epoch = self.epoch;
        let schema = self.schema;
        let name = self.name.clone();
        let path = PathBuf::from(&self.path);
        let selection = self.bound.get(slot).cloned().flatten();
        let (sender, receiver) = mpsc::channel();
        let worker = self.worker.spawn(move || {
            let result = (|| -> Result<Outcome, String> {
                let library = PresetLibrary::new(
                    schema,
                    PresetLibrary::default_path(schema).map_err(|error| error.to_string())?,
                );
                let selected = || {
                    selection
                        .as_ref()
                        .ok_or_else(|| "Reconnect or select a library preset first".to_owned())
                };
                match action {
                    Action::Refresh => library.list().map(Outcome::Listed),
                    Action::Load => library.reconnect(&selected()?.id).and_then(|preset| {
                        let preset = preset.ok_or_else(|| {
                            std::io::Error::new(
                                std::io::ErrorKind::NotFound,
                                "The preset disappeared. Refresh the library",
                            )
                        })?;
                        if preset.revision != selected().map_err(std::io::Error::other)?.revision {
                            return Err(std::io::Error::other("The preset changed. Refresh the library"));
                        }
                        Ok(Outcome::Loaded(preset))
                    }),
                    Action::SaveAs => library.create(&name, sound).map(Outcome::Saved),
                    Action::Save => library.update(selected()?, &name, sound).map(Outcome::Saved),
                    Action::Rename => library
                        .update(selected()?, &name, selected()?.sound)
                        .map(Outcome::Renamed),
                    Action::Delete => library.delete(selected()?).map(|()| Outcome::Deleted),
                    Action::Import => library.import(&path).map(|_| Outcome::Imported),
                    Action::Export => library.export(selected()?, &path).map(|()| Outcome::Exported),
                    Action::Reconnect => library
                        .reconnect(&identity.ok_or_else(|| "No preset identity in this slot".to_owned())?)
                        .and_then(|preset| {
                            preset.ok_or_else(|| {
                                std::io::Error::new(
                                    std::io::ErrorKind::NotFound,
                                    "The selected preset is not in the library",
                                )
                            })
                        })
                        .map(Outcome::Reconnected),
                }
                .map_err(|error| error.to_string())
            })();
            let _ = sender.send(Completion {
                generation,
                epoch,
                slot,
                local_revision,
                result,
            });
        });
        match worker {
            Ok(true) => self.receiver = Some(receiver),
            Ok(false) => {}
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}
