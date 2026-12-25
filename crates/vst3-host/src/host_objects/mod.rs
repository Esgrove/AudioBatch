//! The COM objects the host gives to plugins.
//!
//! `HostApplication` is the context plugins are initialized with, and it creates messages and attribute lists.
//! `MemoryStream` carries plugin state, `ComponentHandler` receives parameter edits and restart requests,
//! and `ParameterChanges` delivers parameter values to `process`.
//! `EditQueue` holds the edits between the handler and the processor.
//! None of them lock or allocate in the calls a plugin makes from its processing thread,
//! except that an edit made there allocates once more parameters than the queue has room for wait in its overflow.

mod application;
mod attributes;
mod component_handler;
mod edit_queue;
mod parameter_changes;
mod stream;

pub use application::HostApplication;
pub use component_handler::{ComponentHandler, RestartAction, RestartFlags};
pub use edit_queue::{EDIT_QUEUE_CAPACITY, EditQueue, ParameterEdit};
pub use parameter_changes::ParameterChanges;
pub use stream::MemoryStream;
