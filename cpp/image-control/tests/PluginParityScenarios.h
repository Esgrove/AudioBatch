/// PluginParityScenarios declares the independent semantic controls and ordered workloads for the parity host,
/// and the products it compares, ImageControl and MS Control.

#pragma once

#include <array>
#include <cstdint>
#include <string>
#include <vector>

namespace esgrove::image_control::test
{
/// Both implementations map normalized automation onto the same Recover percentage range.
inline constexpr double RECOVER_COMMON_MAX_PERCENT {200.0};
/// Plain values of the Phase choice.
inline constexpr double LINEAR_PHASE {0.0};
inline constexpr double MINIMUM_PHASE {1.0};
/// Plain values of the Slope choice.
inline constexpr double SLOPE_24 {0.0};
inline constexpr double SLOPE_48 {1.0};

/// Both semantic catalogues append the same routing triplet for each band.
inline constexpr int FIRST_BAND_ROUTING {36};
inline constexpr std::array BAND_ROUTING_NAMES {"Swap L/R", "Invert Left", "Invert Right"};

/// The independently specified shared plain-unit parameter domain.
enum class Kind : std::uint8_t { frequency, gain, width, recover, pan, toggle, choice };
/// Independent expected output laws, deliberately separate from production DSP code.
/// Silence is exact, and a null is silent within the residual limits.
enum class Oracle : std::uint8_t {
    none,
    delayed,
    silence,
    null,
    gain,
    panLeft,
    panRight,
    balanceLeft,
    balanceRight,
    mono,
    side,
    swapped,
    /// Unlike a direct channel swap, summing filtered bands can round the reconstructed samples.
    swappedBands,
    inverted,
};
/// Input transforms cover polarity consistency and distinct channel ordering without assuming recovery symmetry.
enum class Signal : std::uint8_t { ordinary, inverted, swapped, antiPhase, impulse, silence };

/// One semantic parameter maps differing host-visible names without relying on either host index order.
/// The plain value of a choice is the index of its name in choices, which every other kind leaves empty.
struct ParameterSpec {
    std::string cppName;
    std::string rustName;
    Kind kind {Kind::gain};
    double neutral {0.0};
    /// The explicit empty vector lets designated initializers leave the choices out,
    /// which Clang reports for a member without an initializer and clang-tidy calls redundant for empty braces.
    std::vector<std::string> choices {std::vector<std::string> {}};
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

/// Channel counts of the main input and output bus.
struct BusLayout {
    int inputs {2};
    int outputs {2};
};
/// One plugin with a C++ and a Rust implementation, and everything the host compares of it.
/// The parameter indices refer to the semantic order of its parameters.
struct Product {
    std::string cppName;
    std::string rustName;
    std::vector<BusLayout> layouts;
    std::vector<ParameterSpec> parameters;
    std::vector<Scenario> scenarios;
    int bypassParameter {0};
    int outputGainParameter {0};
    int phaseParameter {0};
};

Scenario allBandsSwapped(std::vector<Setting> settings);
void appendBandRoutingScenarios(
    std::vector<Scenario>& scenarios,
    std::vector<Setting> neutral,
    std::vector<Setting> recovering
);
ParameterSpec phaseSpec(double neutral);
ParameterSpec slopeSpec();
Product imageControlProduct();
Product msControlProduct();
void append(std::vector<Setting>& destination, const std::vector<Setting>& source);
}  // namespace esgrove::image_control::test
