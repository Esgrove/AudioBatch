//! Contracts of the linear-phase bank: idle kernel adoption and filter outputs computed on demand.

use std::time::{Duration, Instant};

use plugin_shared_dsp::{BankRequest, LinearBank, PARTITION_SIZE};

/// Sample rate of every test bank, in hertz.
const SAMPLE_RATE: f32 = 48_000.0;
/// Crossover frequencies in hertz that every test bank starts with.
const INITIAL_CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];
/// Longest wait for the background designer before a test fails.
const DESIGN_TIMEOUT: Duration = Duration::from_secs(5);
/// Request for every filter output of the bank.
const EVERY_OUTPUT: BankRequest = BankRequest {
    lowpasses: true,
    quadrature: true,
    quadrature_mid: true,
};

/// Creates a bank at the test sample rate.
fn bank(crossovers: [f32; 3]) -> LinearBank<3> {
    LinearBank::new(crossovers, SAMPLE_RATE).expect("bank")
}

/// Returns one partition of a deterministic broadband stereo signal with independent channels.
fn partition(index: usize) -> [[f32; 2]; PARTITION_SIZE] {
    std::array::from_fn(|sample| {
        let position = (index * PARTITION_SIZE + sample) as f32;
        [
            (position * 0.013).sin().mul_add(0.4, (position * 0.71).sin() * 0.2),
            (position * 0.047).cos().mul_add(0.3, (position * 1.9).sin() * 0.1),
        ]
    })
}

/// Returns the bits of every filter output and dry frame of the bank's current partition.
fn output_bits(bank: &LinearBank<3>) -> Vec<u32> {
    bank.partition()
        .iter()
        .flat_map(|sample| {
            sample
                .mid
                .into_iter()
                .chain(sample.side)
                .chain(sample.quadrature)
                .chain([sample.quadrature_full])
                .chain(sample.quadrature_mid)
                .chain([sample.quadrature_mid_full])
                .chain(sample.dry)
        })
        .map(f32::to_bits)
        .collect()
}

/// Adopts finished kernels without pushing a partition, until the bank uses the wanted crossovers.
fn adopt_until(bank: &mut LinearBank<3>, crossovers: [f32; 3]) {
    let deadline = Instant::now() + DESIGN_TIMEOUT;
    while bank.active_crossovers().map(f32::to_bits) != crossovers.map(f32::to_bits) {
        assert!(Instant::now() < deadline, "an idle bank must adopt {crossovers:?}");
        std::thread::sleep(Duration::from_millis(1));
        bank.adopt_finished_kernels();
    }
}

/// Crossovers that change several times while the bank is idle leave it on the newest kernels,
/// so its first partition afterwards matches a new bank bit for bit, without a crossfade from older kernels.
#[test]
fn idle_bank_resumes_with_the_newest_crossovers() {
    let requests = [
        [150.0, 900.0, 7000.0],
        [60.0, 700.0, 3000.0],
        [180.0, 1500.0, 11_000.0],
        [250.0, 2000.0, 9000.0],
    ];
    let [.., newest] = requests;
    let mut idle = bank(INITIAL_CROSSOVERS);
    for request in requests {
        assert!(idle.set_crossovers(request));
        // The designer finishes several generations, which wait in its queue.
        std::thread::sleep(Duration::from_millis(40));
    }
    adopt_until(&mut idle, newest);

    let mut fresh = bank(newest);
    for index in 0..40 {
        for bank in [&mut idle, &mut fresh] {
            bank.push_partition(&partition(index), true);
            bank.compute(EVERY_OUTPUT);
        }
        assert!(output_bits(&idle) == output_bits(&fresh), "partition {index}");
    }
}

/// Offline requests are designed synchronously, so an idle offline bank adopts them in one call.
#[test]
fn idle_offline_bank_adopts_a_request_at_once() {
    let mut bank = bank(INITIAL_CROSSOVERS);
    bank.set_offline(true).expect("offline");
    for request in [[150.0, 900.0, 7000.0], [250.0, 2000.0, 9000.0]] {
        assert!(bank.set_crossovers(request));
        bank.adopt_finished_kernels();
        assert_eq!(bank.active_crossovers().map(f32::to_bits), request.map(f32::to_bits));
    }
}

/// Outputs computed late, one kind at a time, or after partitions
/// that skipped them are bit for bit those of a bank that computes everything for every partition,
/// including the partition that crossfades to new kernels.
#[test]
fn outputs_computed_on_demand_match_outputs_computed_always() {
    /// Partition whose push captures the new kernels.
    const REPLACED_PARTITION: usize = 36;
    let mut always = bank(INITIAL_CROSSOVERS);
    let mut on_demand = bank(INITIAL_CROSSOVERS);
    for bank in [&mut always, &mut on_demand] {
        bank.set_offline(true).expect("offline");
    }
    for index in 0..REPLACED_PARTITION + 4 {
        for bank in [&mut always, &mut on_demand] {
            if index == REPLACED_PARTITION {
                assert!(bank.set_crossovers([250.0, 2000.0, 9000.0]));
            }
            bank.push_partition(&partition(index), true);
        }
        always.compute(EVERY_OUTPUT);
        if index < REPLACED_PARTITION {
            continue;
        }
        on_demand.compute(BankRequest {
            quadrature: true,
            ..BankRequest::default()
        });
        on_demand.compute(BankRequest {
            lowpasses: true,
            ..BankRequest::default()
        });
        assert!(on_demand.partition().iter().all(
            |sample| sample.quadrature_mid_full.to_bits() == 0 && sample.quadrature_mid.map(f32::to_bits) == [0; 3]
        ));
        on_demand.compute(BankRequest {
            quadrature_mid: true,
            ..BankRequest::default()
        });
        assert!(output_bits(&on_demand) == output_bits(&always), "partition {index}");
        // A repeated request changes nothing.
        on_demand.compute(EVERY_OUTPUT);
        assert!(output_bits(&on_demand) == output_bits(&always), "partition {index}");
    }
}
