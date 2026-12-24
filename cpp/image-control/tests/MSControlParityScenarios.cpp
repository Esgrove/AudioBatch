/// MSControlParityScenarios defines the semantic parameters and the parity workloads of both MS Control plugins:
/// the strip, the buses, the Pan laws, the Listen choices, the audition switches, and the bands in every phase mode.

#include "tests/PluginParityScenarios.h"
#include <fmt/format.h>
#include <string_view>

#include <algorithm>
#include <array>
#include <cstddef>
#include <string>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Semantic parameter indices of this catalogue, independent of either plugin's exposed host indices.
constexpr int MID {0};
constexpr int SIDE {1};
constexpr int WIDTH {2};
constexpr int RECOVER {3};
constexpr int PAN {4};
constexpr int PAN_LAW {5};
constexpr int SWAP {6};
constexpr int INVERT_LEFT {7};
constexpr int INVERT_RIGHT {8};
constexpr int OUTPUT_GAIN {9};
constexpr int LISTEN {10};
constexpr int BYPASS {11};
constexpr int DELTA {12};
constexpr int MONO {13};
constexpr int PHASE {14};
constexpr int SLOPE {15};
constexpr int BAND_COUNT {16};
/// First of the three crossovers.
constexpr int CROSSOVERS {17};
/// First of the per-band controls, ordered by band and then by field.
constexpr int BANDS {20};
/// Per-band fields.
constexpr int BAND_MID {0};
constexpr int BAND_SIDE {1};
constexpr int BAND_WIDTH {2};
constexpr int BAND_SOLO {3};
constexpr int BAND_FIELDS {4};
constexpr int MAX_BANDS {4};

/// Plain values of the Pan law choice.
constexpr double TRANSFER {0.0};
constexpr double BALANCE {1.0};
/// Plain values of the Listen choice.
constexpr double LISTEN_STEREO {0.0};
constexpr double LISTEN_MID {1.0};
constexpr double LISTEN_SIDE {2.0};
constexpr double LISTEN_DELTA {3.0};

/// Workloads that run with every block pattern.
constexpr std::array<std::string_view, 7> EVERY_PATTERN_SCENARIOS {
    "linear_band_routing_glide",
    "minimum_24_band_routing_glide",
    "minimum_24_neutral",
    "minimum_24_active",
    "minimum_24_automation",
    "linear_active",
    "phase_switch",
};

/// Returns the semantic index of a band control, with bands counted from zero.
constexpr int bandParameter(const int band, const int field)
{
    return BANDS + band * BAND_FIELDS + field;
}

/// Selects two to four bands.
constexpr Setting bandCount(const int bands)
{
    return {.parameter = BAND_COUNT, .value = static_cast<double>(bands - 2)};
}

/// Selects a number of bands with different trims in every one of them and crossovers away from their defaults.
std::vector<Setting> trimmedBands(const int bands)
{
    constexpr std::array crossovers {200.0, 1200.0, 6000.0};
    constexpr std::array midTrims {-3.0, 2.0, -6.0, 4.0};
    constexpr std::array sideTrims {3.0, -60.0, 1.0, -4.0};
    constexpr std::array widthTrims {0.5, 1.5, 0.0, 2.0};
    std::vector settings {bandCount(bands)};
    for (std::size_t crossover = 0; crossover < crossovers.size(); ++crossover) {
        settings.push_back({.parameter = CROSSOVERS + static_cast<int>(crossover), .value = crossovers.at(crossover)});
    }
    for (int band = 0; band < bands; ++band) {
        const auto index = static_cast<std::size_t>(band);
        settings.push_back({.parameter = bandParameter(band, BAND_MID), .value = midTrims.at(index)});
        settings.push_back({.parameter = bandParameter(band, BAND_SIDE), .value = sideTrims.at(index)});
        settings.push_back({.parameter = bandParameter(band, BAND_WIDTH), .value = widthTrims.at(index)});
    }
    return settings;
}

/// Combines settings, where a later value of the same parameter wins.
std::vector<Setting> combine(std::vector<Setting> settings, const std::vector<Setting>& others)
{
    append(settings, others);
    return settings;
}

/// Defines the workloads of the strip that play the single band, which no crossover changes.
/// Their full-band laws are known in every phase mode, delayed by the latency of the mode.
std::vector<Scenario> stripScenarios()
{
    return {
        {"neutral", {}, {}, Oracle::delayed},
        {"neutral_impulse", {}, {}, Oracle::delayed, Signal::impulse},
        {"neutral_silence", {}, {}, Oracle::delayed, Signal::silence},
        {"neutral_delta", {{.parameter = DELTA, .value = 1.0}}, {}, Oracle::silence},
        {"output_gain", {{.parameter = OUTPUT_GAIN, .value = -6.0}}, {}, Oracle::gain},
        {"mid_side_gain", {{.parameter = MID, .value = -6.0}, {.parameter = SIDE, .value = -6.0}}, {}, Oracle::gain},
        {"swap", {{.parameter = SWAP, .value = 1.0}}, {}, Oracle::swapped},
        {
            "invert_both",
            {{.parameter = INVERT_LEFT, .value = 1.0}, {.parameter = INVERT_RIGHT, .value = 1.0}},
            {},
            Oracle::inverted,
        },
        {
            "swap_invert_left",
            {
                {.parameter = SWAP, .value = 1.0},
                {.parameter = INVERT_LEFT, .value = 1.0},
                {.parameter = WIDTH, .value = 0.6},
                {.parameter = MID, .value = -2.0},
            },
        },
        {"width_zero", {{.parameter = WIDTH, .value = 0.0}}, {}, Oracle::mono},
        {"width_double", {{.parameter = WIDTH, .value = 2.0}, {.parameter = SIDE, .value = 3.0}}},
        {"recover_100", {{.parameter = WIDTH, .value = 0.25}, {.parameter = RECOVER, .value = 100.0}}},
        {
            "recover_anti_phase",
            {{.parameter = WIDTH, .value = 0.0}, {.parameter = RECOVER, .value = RECOVER_COMMON_MAX_PERCENT}},
            {},
            Oracle::none,
            Signal::antiPhase,
        },
        {
            "recover_mid_off",
            {
                {.parameter = MID, .value = -60.0},
                {.parameter = WIDTH, .value = 0.0},
                {.parameter = RECOVER, .value = RECOVER_COMMON_MAX_PERCENT},
            },
        },
        {
            "recover_neutral_delta",
            {{.parameter = RECOVER, .value = 100.0}, {.parameter = DELTA, .value = 1.0}},
            {},
            Oracle::null,
        },
        {
            "pan_transfer_left",
            {{.parameter = PAN_LAW, .value = TRANSFER}, {.parameter = PAN, .value = -100.0}},
            {},
            Oracle::panLeft,
        },
        {
            "pan_transfer_right",
            {{.parameter = PAN_LAW, .value = TRANSFER}, {.parameter = PAN, .value = 100.0}},
            {},
            Oracle::panRight,
        },
        {
            "pan_balance_left",
            {{.parameter = PAN_LAW, .value = BALANCE}, {.parameter = PAN, .value = -100.0}},
            {},
            Oracle::balanceLeft,
        },
        {
            "pan_balance_right",
            {{.parameter = PAN_LAW, .value = BALANCE}, {.parameter = PAN, .value = 100.0}},
            {},
            Oracle::balanceRight,
        },
        {
            "pan_automation",
            {{.parameter = PAN_LAW, .value = TRANSFER}, {.parameter = PAN, .value = -35.0}},
            {
                {.frame = 4096, .settings = {{.parameter = PAN, .value = 60.0}}},
                {.frame = 8192, .settings = {{.parameter = PAN_LAW, .value = BALANCE}}},
                {.frame = 12'288, .settings = {{.parameter = PAN, .value = -80.0}}},
                {.frame = 16'384, .settings = {{.parameter = PAN_LAW, .value = TRANSFER}}},
            },
        },
        {"listen_mid", {{.parameter = LISTEN, .value = LISTEN_MID}}, {}, Oracle::mono},
        {"listen_side", {{.parameter = LISTEN, .value = LISTEN_SIDE}}, {}, Oracle::side},
        {"listen_neutral_delta", {{.parameter = LISTEN, .value = LISTEN_DELTA}}, {}, Oracle::silence},
        {"mono", {{.parameter = MONO, .value = 1.0}}, {}, Oracle::mono},
        {
            "mono_bypass",
            {
                {.parameter = MONO, .value = 1.0},
                {.parameter = BYPASS, .value = 1.0},
                {.parameter = WIDTH, .value = 2.0},
            },
            {},
            Oracle::mono,
        },
    };
}

/// Defines the workloads that split the signal into two to four bands, whose crossovers depend on the phase mode.
std::vector<Scenario> bandScenarios()
{
    const std::vector<Setting> recovering {
        {.parameter = WIDTH, .value = 0.4},
        {.parameter = RECOVER, .value = 75.0},
    };
    std::vector<Scenario> result {
        {
            "active",
            combine(
                trimmedBands(3),
                {
                    {.parameter = MID, .value = -2.0},
                    {.parameter = SIDE, .value = 3.0},
                    {.parameter = WIDTH, .value = 0.7},
                    {.parameter = RECOVER, .value = 60.0},
                    {.parameter = PAN, .value = -25.0},
                    {.parameter = OUTPUT_GAIN, .value = -1.5},
                }
            ),
        },
        {
            "automation",
            {},
            {
                {.frame = 2048,
                 .settings
                 = {{.parameter = WIDTH, .value = 0.25},
                    {.parameter = RECOVER, .value = 100.0},
                    {.parameter = bandParameter(1, BAND_MID), .value = -4.0},},},
                {.frame = 5120,
                 .settings
                 = {{.parameter = DELTA, .value = 1.0},
                    {.parameter = bandParameter(0, BAND_SOLO), .value = 1.0},
                    {.parameter = SWAP, .value = 1.0},},},
                {.frame = 8192,
                 .settings
                 = {{.parameter = LISTEN, .value = LISTEN_SIDE},
                    {.parameter = DELTA, .value = 0.0},
                    {.parameter = INVERT_RIGHT, .value = 1.0},},},
                {.frame = 11'264, .settings = {{.parameter = BYPASS, .value = 1.0}, {.parameter = MONO, .value = 1.0}}},
                {.frame = 14'336,
                 .settings
                 = {{.parameter = BYPASS, .value = 0.0},
                    {.parameter = LISTEN, .value = LISTEN_STEREO},
                    {.parameter = MONO, .value = 0.0},
                    {.parameter = RECOVER, .value = 0.0},},},
                {.frame = 17'408,
                 .settings
                 = {{.parameter = WIDTH, .value = 1.0},
                    {.parameter = bandParameter(0, BAND_SOLO), .value = 0.0},
                    {.parameter = bandParameter(1, BAND_MID), .value = 0.0},},},
            },
        },
        {"bands_2_recover", combine(trimmedBands(2), recovering)},
        {"bands_3_recover", combine(trimmedBands(3), recovering)},
        {"bands_4_recover", combine(trimmedBands(4), recovering)},
        {
            "band_count",
            trimmedBands(4),
            {
                {.frame = 4096, .settings = {bandCount(2)}},
                {.frame = 8192, .settings = {bandCount(3)}},
                {.frame = 12'288, .settings = {bandCount(4)}},
                // The next count comes during the 20 ms crossfade of this one at every sample rate.
                {.frame = 12'588, .settings = {bandCount(2)}},
            },
        },
        {
            "crossover_glide",
            combine(trimmedBands(4), recovering),
            {
                {.frame = 4096,
                 .settings
                 = {{.parameter = CROSSOVERS, .value = 40.0},
                    {.parameter = CROSSOVERS + 1, .value = 500.0},
                    {.parameter = CROSSOVERS + 2, .value = 3000.0},},},
                {.frame = 8192,
                 .settings
                 = {{.parameter = CROSSOVERS, .value = 900.0},
                    {.parameter = CROSSOVERS + 1, .value = 5000.0},
                    {.parameter = CROSSOVERS + 2, .value = 16'000.0},},},
                {.frame = 8492, .settings = {{.parameter = CROSSOVERS + 1, .value = 1500.0}}},
            },
        },
        {
            "solos",
            combine(trimmedBands(4), {{.parameter = bandParameter(1, BAND_SOLO), .value = 1.0}}),
            {{.frame = 8192, .settings = {{.parameter = bandParameter(3, BAND_SOLO), .value = 1.0}}}},
        },
        {
            "solo_neutral_delta",
            {
                bandCount(4),
                {.parameter = bandParameter(2, BAND_SOLO), .value = 1.0},
                {.parameter = DELTA, .value = 1.0},
            },
            {},
            Oracle::null,
        },
        {"delta_active", combine(trimmedBands(3), {{.parameter = DELTA, .value = 1.0}})},
        {"listen_delta_active", combine(trimmedBands(3), {{.parameter = LISTEN, .value = LISTEN_DELTA}})},
        {"listen_mid_active", combine(trimmedBands(4), {{.parameter = LISTEN, .value = LISTEN_MID}})},
        {"listen_side_active", combine(trimmedBands(4), {{.parameter = LISTEN, .value = LISTEN_SIDE}})},
        {
            "mono_active",
            combine(trimmedBands(2), {{.parameter = PAN, .value = 50.0}, {.parameter = MONO, .value = 1.0}}),
        },
        {
            "bypass_active",
            combine(
                trimmedBands(4),
                {
                    {.parameter = OUTPUT_GAIN, .value = -12.0},
                    {.parameter = DELTA, .value = 1.0},
                    {.parameter = BYPASS, .value = 1.0},
                }
            ),
            {},
            Oracle::delayed,
        },
    };
    appendBandRoutingScenarios(result, {bandCount(MAX_BANDS)}, combine(trimmedBands(MAX_BANDS), recovering));
    for (int bands = 2; bands <= MAX_BANDS; ++bands) {
        for (int band = 0; band < bands; ++band) {
            result.push_back({
                fmt::format("bands_{}_solo_{}", bands, band + 1),
                {bandCount(bands), {.parameter = bandParameter(band, BAND_SOLO), .value = 1.0}},
            });
        }
    }
    return result;
}

/// Switches the phase mode and the slope during playback, with bands and recovery active.
/// The slope changes once in linear-phase mode, where it only takes effect with the next switch,
/// and the last switch follows a crossover change, so both modes start from the newest crossovers.
Scenario phaseSwitchScenario()
{
    return {
        "phase_switch",
        combine(trimmedBands(3), {{.parameter = WIDTH, .value = 0.5}, {.parameter = RECOVER, .value = 100.0}}),
        {
            {.frame = 3072, .settings = {{.parameter = PHASE, .value = LINEAR_PHASE}}},
            {.frame = 6144, .settings = {{.parameter = SLOPE, .value = SLOPE_48}}},
            {.frame = 9216, .settings = {{.parameter = PHASE, .value = MINIMUM_PHASE}}},
            {.frame = 12'288, .settings = {{.parameter = SLOPE, .value = SLOPE_24}}},
            {
                .frame = 15'360,
                .settings = {{.parameter = CROSSOVERS, .value = 300.0}, {.parameter = PHASE, .value = LINEAR_PHASE}},
            },
        },
    };
}

/// Copies scenarios into a phase mode with a slope, with the mode in front of their names.
/// A null through the filters is exact in minimum-phase mode, where Delta subtracts a copy of the same calculation.
/// Linear-phase mode sums the bands of the two signals in another order, so only rounding may remain.
std::vector<Scenario> inPhase(
    std::vector<Scenario> sources,
    const std::string_view prefix,
    const double phase,
    const double slope
)
{
    for (auto& scenario : sources) {
        scenario.name = fmt::format("{}_{}", prefix, scenario.name);

        if (scenario.oracle == Oracle::null && phase > LINEAR_PHASE) {
            scenario.oracle = Oracle::silence;
        }
        append(scenario.settings, {{.parameter = PHASE, .value = phase}, {.parameter = SLOPE, .value = slope}});
    }
    return sources;
}

/// Defines all semantic controls, whose names both plugins share, independently of production parameter registries.
std::vector<ParameterSpec> parameters()
{
    std::vector<ParameterSpec> result {
        {.cppName = "Mid", .rustName = "Mid", .kind = Kind::gain},
        {.cppName = "Side", .rustName = "Side", .kind = Kind::gain},
        {.cppName = "Width", .rustName = "Width", .kind = Kind::width, .neutral = 1.0},
        {.cppName = "Recover", .rustName = "Recover", .kind = Kind::recover},
        {.cppName = "Pan", .rustName = "Pan", .kind = Kind::pan},
        {.cppName = "Pan Law", .rustName = "Pan Law", .kind = Kind::choice, .choices = {"Transfer", "Balance"}},
        {.cppName = "Swap L/R", .rustName = "Swap L/R", .kind = Kind::toggle},
        {.cppName = "Invert Left", .rustName = "Invert Left", .kind = Kind::toggle},
        {.cppName = "Invert Right", .rustName = "Invert Right", .kind = Kind::toggle},
        {.cppName = "Output Gain", .rustName = "Output Gain", .kind = Kind::gain},
        {
            .cppName = "Listen",
            .rustName = "Listen",
            .kind = Kind::choice,
            .choices = {"Stereo", "Mid", "Side", "Delta"},
        },
        {.cppName = "Bypass", .rustName = "Bypass", .kind = Kind::toggle},
        {.cppName = "Delta", .rustName = "Delta", .kind = Kind::toggle},
        {.cppName = "Mono", .rustName = "Mono", .kind = Kind::toggle},
        phaseSpec(MINIMUM_PHASE),
        slopeSpec(),
        {.cppName = "Bands", .rustName = "Bands", .kind = Kind::choice, .choices = {"2", "3", "4"}},
    };
    constexpr std::array crossoverNames {"Low Crossover", "Mid Crossover", "High Crossover"};
    constexpr std::array crossoverFrequencies {120.0, 500.0, 5000.0};
    for (std::size_t crossover = 0; crossover < crossoverNames.size(); ++crossover) {
        result.push_back({
            .cppName = crossoverNames.at(crossover),
            .rustName = crossoverNames.at(crossover),
            .kind = Kind::frequency,
            .neutral = crossoverFrequencies.at(crossover),
        });
    }
    constexpr std::array fieldNames {"Mid", "Side", "Width", "Solo"};
    constexpr std::array fieldKinds {Kind::gain, Kind::gain, Kind::width, Kind::toggle};
    for (int band = 0; band < MAX_BANDS; ++band) {
        for (std::size_t field = 0; field < fieldNames.size(); ++field) {
            const auto bandControl = fmt::format("Band {}: {}", band + 1, fieldNames.at(field));
            result.push_back({
                .cppName = bandControl,
                .rustName = bandControl,
                .kind = fieldKinds.at(field),
                .neutral = fieldKinds.at(field) == Kind::width ? 1.0 : 0.0,
            });
        }
    }
    static_assert(BANDS + MAX_BANDS * BAND_FIELDS == FIRST_BAND_ROUTING);
    for (int band = 0; band < MAX_BANDS; ++band) {
        for (const auto* name : BAND_ROUTING_NAMES) {
            const auto control = fmt::format("Band {}: {}", band + 1, name);
            result.push_back({.cppName = control, .rustName = control, .kind = Kind::toggle});
        }
    }
    return result;
}

/// Runs the strip in both phase modes and the bands also with both slopes, then the switches between the modes.
std::vector<Scenario> scenarios()
{
    auto result = inPhase(stripScenarios(), "minimum_24", MINIMUM_PHASE, SLOPE_24);
    for (const auto& group :
         {
             inPhase(bandScenarios(), "minimum_24", MINIMUM_PHASE, SLOPE_24),
             inPhase(bandScenarios(), "minimum_48", MINIMUM_PHASE, SLOPE_48),
             inPhase(stripScenarios(), "linear", LINEAR_PHASE, SLOPE_24),
             inPhase(bandScenarios(), "linear", LINEAR_PHASE, SLOPE_24),
         })
    {
        result.insert(result.end(), group.begin(), group.end());
    }
    result.push_back(allBandsSwapped({bandCount(MAX_BANDS), {.parameter = PHASE, .value = LINEAR_PHASE}}));
    result.push_back(phaseSwitchScenario());
    for (auto& scenario : result) {
        scenario.everyPattern = std::ranges::contains(EVERY_PATTERN_SCENARIOS, scenario.name);
    }
    return result;
}
}  // namespace

/// Describes both MS Control plugins with the three bus layouts they support.
Product msControlProduct()
{
    return {
        .cppName = "MS Control",
        .rustName = "MS Control RS",
        .layouts = {{.inputs = 1, .outputs = 1}, {.inputs = 2, .outputs = 2}, {.inputs = 1, .outputs = 2}},
        .parameters = parameters(),
        .scenarios = scenarios(),
        .bypassParameter = BYPASS,
        .outputGainParameter = OUTPUT_GAIN,
        .phaseParameter = PHASE,
    };
}
}  // namespace esgrove::image_control::test
