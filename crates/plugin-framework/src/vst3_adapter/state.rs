//! Bounded length-prefixed JSON persistence with complete detached validation before publication.

#![expect(unsafe_code, reason = "transfers bounded bytes through the host's VST3 stream ABI")]

use vst3::ComRef;
use vst3::Steinberg::{IBStream, IBStreamTrait as _, kResultOk};

use crate::description::PluginDescription;
use crate::runtime::Instance;
use crate::sound::{MAXIMUM_STATE_BYTES, StateError};

/// Restores parameters without entering audio-owned history or waiting for the GUI.
///
/// # Safety
///
/// A non-null stream must reference a live host `IBStream` throughout this call.
pub(super) unsafe fn restore<P: PluginDescription>(
    stream: *mut IBStream,
    instance: &Instance<P>,
) -> Result<(), StateError> {
    // SAFETY: caller guarantees a valid stream or null, rejected here.
    let stream = unsafe { ComRef::from_raw(stream) }.ok_or(StateError::Stream)?;
    let mut length = [0_u8; 4];
    transfer_read(&stream, &mut length)?;
    let length = usize::try_from(u32::from_le_bytes(length)).map_err(|_| StateError::Invalid)?;
    if length == 0 || length > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    let mut bytes = vec![0; length];
    transfer_read(&stream, &mut bytes)?;
    P::restore_state(instance, &bytes)
}

/// Serializes an independent snapshot on a non-audio state thread, using only short geometry locking.
///
/// # Safety
///
/// A non-null stream must reference a live writable host `IBStream` throughout this call.
pub(super) unsafe fn save<P: PluginDescription>(
    stream: *mut IBStream,
    instance: &Instance<P>,
) -> Result<(), StateError> {
    // SAFETY: caller guarantees a valid stream or null, rejected here.
    let stream = unsafe { ComRef::from_raw(stream) }.ok_or(StateError::Stream)?;
    let mut bytes = P::save_state(instance)?;
    if bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    let mut length = u32::try_from(bytes.len())
        .map_err(|_| StateError::Invalid)?
        .to_le_bytes();
    transfer_write(&stream, &mut length)?;
    transfer_write(&stream, &mut bytes)
}

/// Reads exactly the requested bounded bytes, rejecting EOF and impossible progress reports.
fn transfer_read(stream: &ComRef<'_, IBStream>, mut bytes: &mut [u8]) -> Result<(), StateError> {
    while !bytes.is_empty() {
        let count = i32::try_from(bytes.len()).map_err(|_| StateError::Invalid)?;
        let mut transferred = 0;
        // SAFETY: the bounded writable buffer covers count bytes, and the stream remains alive.
        let result = unsafe { stream.read(bytes.as_mut_ptr().cast(), count, &raw mut transferred) };
        if result != kResultOk || transferred <= 0 || transferred > count {
            return Err(StateError::Stream);
        }
        bytes = bytes.get_mut(transferred as usize..).ok_or(StateError::Stream)?;
    }
    Ok(())
}

/// Writes all bytes while rejecting a failed stream or one that makes no progress.
fn transfer_write(stream: &ComRef<'_, IBStream>, mut bytes: &mut [u8]) -> Result<(), StateError> {
    while !bytes.is_empty() {
        let count = i32::try_from(bytes.len()).map_err(|_| StateError::Invalid)?;
        let mut transferred = 0;
        // SAFETY: the bounded readable buffer covers count bytes, and the stream remains alive.
        let result = unsafe { stream.write(bytes.as_mut_ptr().cast(), count, &raw mut transferred) };
        if result != kResultOk || transferred <= 0 || transferred > count {
            return Err(StateError::Stream);
        }
        bytes = bytes.get_mut(transferred as usize..).ok_or(StateError::Stream)?;
    }
    Ok(())
}
