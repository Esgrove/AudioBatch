/// PluginParityScenarios declares the independent semantic controls and ordered workloads for the parity host.

#pragma once

#include <cstdint>
#include <string>
#include <vector>

namespace esgrove::image_control::test
{
/// Both implementations map normalized automation onto the same Recover percentage range.
inline constexpr double RECOVER_COMMON_MAX_PERCENT {200.0};
/// Number of semantic sound controls, independent of either plugin's exposed host index order.
inline constexpr int PARAMETER_COUNT {36};
/// Semantic index of the Phase choice, which decides the latency and tail that both plugins report.
inline constexpr int PHASE_PARAMETER {34};
/// Plain values of the Phase choice.
inline constexpr double LINEAR_PHASE {0.0};
inline constexpr double MINIMUM_PHASE {1.0};

/// The independently specified shared plain-unit parameter domain.
enum class Kind : std::uint8_t { frequency, gain, width, recover, pan, toggle, choice };
/// Independent expected output laws, deliberately separate from production DSP code.
enum class Oracle : std::uint8_t { none, delayed, silence, gain, panLeft, panRight, mono };
/// Input transforms cover polarity consistency and distinct channel ordering without assuming recovery symmetry.
enum class Signal : std::uint8_t { ordinary, inverted, swapped, antiPhase, impulse, silence };

/// One semantic parameter maps differing host-visible names without relying on either host index order.
/// The plain value of a choice is the index of its name in choices, which every other kind leaves empty.
struct ParameterSpec {
    std::string cppName;
    std::string rustName;
    Kind kind {Kind::gain};
    double neutral {0.0};
    std::vector<std::string> choices {};
};
/// One plain-unit target is converted through the actual hosted controller's text interface.
struct Setting {
    int parameter {0};
    double value {0.0};
};
/// Block-sampled automation is delivered at identical absolute input-frame boundaries in both hosts.
/// An event without settings only splits the host block.
/// One that waits for a glide comes one control glide after its frame, whatever the sample rate.
struct Event {
    int frame {0};
    std::vector<Setting> settings;
    bool afterGlide {false};
};
/// A bounded workload includes an independent oracle where the fullband law is known analytically.
/// Only the workloads that depend on the host blocks run with every block pattern.
struct Scenario {
    Scenario(
        std::string caseName,
        std::vector<Setting> controls,
        std::vector<Event> automation = {},
        Oracle expectation = Oracle::none,
        Signal source = Signal::ordinary
    );

    std::string name;
    std::vector<Setting> settings;
    std::vector<Event> events;
    Oracle oracle {Oracle::none};
    Signal signal {Signal::ordinary};
    bool everyPattern {false};
};

std::vector<ParameterSpec> parameterSpecs();
std::vector<Scenario> scenarios();
}  // namespace esgrove::image_control::test
