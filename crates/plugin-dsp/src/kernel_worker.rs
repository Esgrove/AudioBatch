//! Background FIR design with coherent atomic requests and bounded ready/retirement ownership transfer.
//!
//! The audio thread moves boxes through SPSC queues without dropping their contents.
//! Only explicit offline mode, stopped destruction, and the worker may allocate or destroy kernels.
//! The worker parks until the audio thread unparks it with new work, which neither allocates nor locks.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, Thread};
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::convolver::KernelSpectra;
use crate::crossover::{CrossoverError, design_kernels, same_crossovers};

/// Bounded publications and retirements, independent of host block size and automation rate.
const QUEUE_CAPACITY: usize = 2;
/// Longest park between passes. Every queue change unparks the worker, so this only bounds a missed wake-up.
const SAFETY_INTERVAL: Duration = Duration::from_millis(250);

/// Processing-thread queue endpoints and a designer joined only during stopped destruction.
pub struct KernelWorker<const COUNT: usize> {
    /// Latest crossover request and worker control flags, shared with the design thread.
    request: Arc<Request<COUNT>>,
    /// Designed kernels waiting for the processing thread to swap them in.
    ready: Consumer<Box<KernelSpectra<COUNT>>>,
    /// Replaced kernels sent back for destruction on the design thread.
    retired: Producer<Box<KernelSpectra<COUNT>>>,
    /// A replaced kernel held back while the retirement queue is full.
    deferred_retirement: Option<Box<KernelSpectra<COUNT>>>,
    /// Design thread, joined once during destruction.
    thread: Option<JoinHandle<()>>,
    /// Worker handle that the audio thread unparks after queueing work.
    waker: Thread,
    /// Sample rate of every kernel this worker designs.
    sample_rate: f32,
    /// Kernel half-length in samples for the prepared sample rate.
    half_length: usize,
}

/// Shared atomic request, with one processing-thread writer and one design-thread reader.
struct Request<const COUNT: usize> {
    /// Requested crossover frequencies as `f32` bits.
    values: [AtomicU32; COUNT],
    /// Sequence lock counter, odd while the writer updates `values`.
    sequence: AtomicU32,
    /// Incremented on every offline mode change, so the worker discards pending designs.
    mode_generation: AtomicU32,
    /// Offline rendering designs synchronously, so the worker publishes nothing.
    offline: AtomicBool,
    /// Asks the worker loop to exit before the join.
    stopping: AtomicBool,
    /// Set when a background design fails, reported without formatting or logging in processing.
    failed: AtomicBool,
    /// Held by the worker during a pass, and by offline entry while it discards queued kernels.
    design_barrier: Mutex<()>,
    /// Completed worker loop passes, observed by tests of idle wake-ups.
    #[cfg(test)]
    passes: AtomicU32,
}

impl<const COUNT: usize> KernelWorker<COUNT> {
    /// Starts the designer after all initial kernels exist, outside callback admission.
    ///
    /// # Errors
    ///
    /// Returns a worker error when the operating system cannot start the design thread.
    pub fn new(crossovers: [f32; COUNT], sample_rate: f32, half_length: usize) -> Result<Self, CrossoverError> {
        let request = Arc::new(Request {
            values: crossovers.map(|value| AtomicU32::new(value.to_bits())),
            sequence: AtomicU32::new(0),
            mode_generation: AtomicU32::new(0),
            offline: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            design_barrier: Mutex::new(()),
            #[cfg(test)]
            passes: AtomicU32::new(0),
        });
        let (ready_producer, ready) = RingBuffer::new(QUEUE_CAPACITY);
        let (retired, retired_consumer) = RingBuffer::new(QUEUE_CAPACITY);
        let worker_request = Arc::clone(&request);
        let thread = thread::Builder::new()
            .name("Crossover kernel design".into())
            .spawn(move || {
                run_worker(
                    &worker_request,
                    ready_producer,
                    retired_consumer,
                    crossovers,
                    sample_rate,
                    half_length,
                );
            })?;
        Ok(Self {
            request,
            ready,
            retired,
            deferred_retirement: None,
            waker: thread.thread().clone(),
            thread: Some(thread),
            sample_rate,
            half_length,
        })
    }

    /// Publishes one complete request using atomics only, then unparks the worker without waiting.
    pub fn request(&self, crossovers: [f32; COUNT]) {
        self.request.sequence.fetch_add(1, Ordering::SeqCst);
        for (destination, value) in self.request.values.iter().zip(crossovers) {
            destination.store(value.to_bits(), Ordering::SeqCst);
        }
        self.request.sequence.fetch_add(1, Ordering::SeqCst);
        self.waker.unpark();
    }

    /// Enables explicit synchronous rendering, joining in-flight publication before discarding queued work.
    /// Entering offline mode may lock and destroy kernels and must never run in a real-time callback.
    pub fn set_offline(&mut self, offline: bool) {
        self.request.offline.store(offline, Ordering::Release);
        self.request.mode_generation.fetch_add(1, Ordering::Release);
        if offline {
            let guard = self
                .request
                .design_barrier
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while let Ok(kernel) = self.ready.pop() {
                drop(kernel);
            }
            drop(self.deferred_retirement.take());
            drop(guard);
        }
        self.waker.unpark();
    }

    /// Returns one ready publication only when the old active allocation has guaranteed retirement capacity.
    pub fn take_ready(&mut self) -> Option<Box<KernelSpectra<COUNT>>> {
        if let Some(kernel) = self.deferred_retirement.take()
            && let Err(rtrb::PushError::Full(kernel)) = self.retired.push(kernel)
        {
            self.deferred_retirement = Some(kernel);
            return None;
        }
        if self.retired.slots() == 0 {
            return None;
        }
        let kernel = self.ready.pop().ok();
        if kernel.is_some() {
            // A pending design can now take the freed ready slot.
            self.waker.unpark();
        }
        kernel
    }

    /// Transfers the old allocation to its sole destruction thread, retaining it if backpressure intervenes.
    pub fn retire(&mut self, kernel: Box<KernelSpectra<COUNT>>) {
        if let Err(rtrb::PushError::Full(kernel)) = self.retired.push(kernel) {
            // take_ready guarantees there is no outstanding deferred allocation when accepting a replacement.
            self.deferred_retirement = Some(kernel);
        }
        self.waker.unpark();
    }

    /// Designs deterministically on the calling offline thread, independently of background scheduling.
    ///
    /// # Errors
    ///
    /// Returns a transform error when kernel design or partition transforms reject their buffers.
    pub fn design_offline(&self, crossovers: [f32; COUNT]) -> Result<Box<KernelSpectra<COUNT>>, CrossoverError> {
        design(crossovers, self.sample_rate, self.half_length)
    }

    /// Reports an internal background transform failure without formatting or logging in processing.
    pub fn failed(&self) -> bool {
        self.request.failed.load(Ordering::Relaxed)
    }
}

impl<const COUNT: usize> Drop for KernelWorker<COUNT> {
    fn drop(&mut self) {
        self.request.stopping.store(true, Ordering::Release);
        self.waker.unpark();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl<const COUNT: usize> Request<COUNT> {
    /// Reads a coherent request in one bounded attempt. A torn read retries after the writer's unpark.
    fn read(&self) -> Option<[f32; COUNT]> {
        let before = self.sequence.load(Ordering::SeqCst);
        if before & 1 != 0 {
            return None;
        }
        let values = self
            .values
            .each_ref()
            .map(|value| f32::from_bits(value.load(Ordering::SeqCst)));
        (self.sequence.load(Ordering::SeqCst) == before).then_some(values)
    }
}

/// Designs complete coherent ordinary/quadrature spectra off the real-time thread.
/// Design always flushes subnormals, so the worker and offline processing produce identical kernels.
///
/// # Errors
///
/// Returns a transform error when kernel design or partition transforms reject their buffers.
pub fn design<const COUNT: usize>(
    crossovers: [f32; COUNT],
    sample_rate: f32,
    half_length: usize,
) -> Result<Box<KernelSpectra<COUNT>>, CrossoverError> {
    let _guard = crate::denormal::DenormalGuard::new();
    let kernels = design_kernels(crossovers, sample_rate, half_length)?;
    Ok(Box::new(KernelSpectra::new(&kernels, crossovers)?))
}

/// Serves requests and destroys retired kernels exclusively on the worker thread.
/// Parks between passes. A pending unpark makes the next park return at once, so no wake-up is lost.
fn run_worker<const COUNT: usize>(
    request: &Request<COUNT>,
    mut ready: Producer<Box<KernelSpectra<COUNT>>>,
    mut retired: Consumer<Box<KernelSpectra<COUNT>>>,
    initial_crossovers: [f32; COUNT],
    sample_rate: f32,
    half_length: usize,
) {
    let mut designed = initial_crossovers;
    let mut mode_generation = 0;
    let mut pending = None;
    while !request.stopping.load(Ordering::Acquire) {
        while let Ok(kernel) = retired.pop() {
            drop(kernel);
        }
        let guard = request
            .design_barrier
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let generation = request.mode_generation.load(Ordering::Acquire);
        if generation != mode_generation {
            mode_generation = generation;
            designed = [0.0; COUNT];
            pending = None;
        }
        if request.offline.load(Ordering::Acquire) {
            pending = None;
            // A later real-time transition must publish the latest request even if it was designed offline.
            designed = [0.0; COUNT];
        } else {
            if let Some(crossovers) = request.read()
                && !same_crossovers(crossovers, designed)
            {
                match design(crossovers, sample_rate, half_length) {
                    Ok(kernel) => {
                        pending = Some(kernel);
                        designed = crossovers;
                    }
                    Err(_) => request.failed.store(true, Ordering::Relaxed),
                }
            }
            if let Some(kernel) = pending.take()
                && let Err(rtrb::PushError::Full(kernel)) = ready.push(kernel)
            {
                pending = Some(kernel);
            }
        }
        drop(guard);
        #[cfg(test)]
        request.passes.fetch_add(1, Ordering::Relaxed);
        // A design left pending by a full ready queue waits for take_ready to unpark the worker.
        thread::park_timeout(SAFETY_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::crossover::half_length;

    /// Starts a worker with three crossovers at 48 kHz.
    fn worker() -> KernelWorker<3> {
        KernelWorker::new(
            [100.0, 500.0, 5000.0],
            48_000.0,
            half_length(48_000.0).expect("valid rate"),
        )
        .expect("worker")
    }

    /// An idle worker sleeps until it has work, instead of waking at a fixed polling rate.
    #[test]
    #[cfg_attr(miri, ignore = "kernel design is verified natively")]
    fn idle_worker_does_not_poll() {
        let worker = worker();
        thread::sleep(Duration::from_millis(500));
        let passes = worker.request.passes.load(Ordering::Relaxed);
        assert!(passes <= 4, "an idle worker woke {passes} times in 500 ms");
    }

    /// A request wakes the worker, which publishes the replacement well within its safety timeout.
    #[test]
    #[cfg_attr(miri, ignore = "kernel design is verified natively")]
    fn request_wakes_the_worker_and_publishes() {
        let mut worker = worker();
        thread::sleep(Duration::from_millis(50));
        worker.request([250.0, 1200.0, 8000.0]);
        let started = Instant::now();
        let kernel = loop {
            if let Some(kernel) = worker.take_ready() {
                break kernel;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "no replacement kernel was published"
            );
            thread::sleep(Duration::from_millis(1));
        };
        worker.retire(kernel);
    }

    /// Destruction wakes a sleeping worker instead of waiting for its timeout.
    #[test]
    #[cfg_attr(miri, ignore = "kernel design is verified natively")]
    fn drop_returns_promptly() {
        let worker = worker();
        thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        drop(worker);
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "dropping an idle worker took {:?}",
            started.elapsed()
        );
    }
}
