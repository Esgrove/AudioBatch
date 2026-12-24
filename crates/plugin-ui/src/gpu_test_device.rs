//! Exclusive native GPU devices for unit tests, which `cargo test` otherwise runs concurrently in one process.
//!
//! An editor renders only on its host's UI thread, so production devices in one process never work concurrently.
//! WARP, the software adapter of Windows machines without a GPU, crashes inside `d3d10warp.dll`
//! when several threads create, use, and release their own Direct3D 12 devices at the same time.
//! Like the interaction test support, the module needs no feature, so the tests of the plugins can use it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use iced_baseview::futures::executor::block_on;
use iced_baseview::wgpu;

/// Held by the one test that currently owns native GPU devices.
static EXCLUSIVE: Mutex<()> = Mutex::new(());

/// Waits until no other test of this process owns a native device.
///
/// Bind the guard once per test before creating a device, because locals drop in reverse order
/// and the guard must outlive every device and resource of the test.
/// A failed test poisons the lock without leaving shared state behind, so later tests still run.
pub fn exclusive() -> MutexGuard<'static, ()> {
    EXCLUSIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Requests the backend that the embedded renderer uses, without a presentation surface.
///
/// The device has an open validation error scope, which the test pops to check its work.
/// The caller must hold the [`exclusive`] guard.
///
/// # Panics
///
/// Panics when the machine has no native GPU adapter, or when it refuses a device with the required limits.
#[must_use]
pub fn native_device(required_limits: wgpu::Limits) -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::DX12
        },
        ..wgpu::InstanceDescriptor::default()
    });
    let adapter =
        block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("native GPU adapter");
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits,
        ..wgpu::DeviceDescriptor::default()
    }))
    .expect("native GPU device");
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    (device, queue)
}
