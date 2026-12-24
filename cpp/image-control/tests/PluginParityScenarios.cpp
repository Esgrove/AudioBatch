/// PluginParityScenarios defines the independent semantic parameter mapping
/// and the ordered parity workloads of both ImageControl plugins,
/// and the specifications that every product shares.

#include "tests/PluginParityScenarios.h"

#include <fmt/format.h>
#include <string_view>

#include <algorithm>
#include <array>
#include <cstddef>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Global semantic indices follow the independent crossover and per-band control specification.
constexpr int OUTPUT_GAIN {27};
constexpr int BYPASS {28};
constexpr int DELTA {29};
constexpr int MONO {30};
constexpr int FULL_BAND_MID {31};
constexpr int FULL_BAND_SIDE {32};
constexpr int FULL_BAND_WIDTH {33};
constexpr int PHASE {34};
constexpr int SLOPE {35};
/// Number of semantic sound controls, independent of either plugin's exposed host index order.
constexpr int PARAMETER_COUNT {48};

/// Selects a routing field in the shared semantic order, not by VST3 parameter id.
constexpr int routingParameter(const int band, const int field)
{
    return FIRST_BAND_ROUTING + band * static_cast<int>(BAND_ROUTING_NAMES.size()) + field;
}

/// Workloads that also run in minimum-phase mode with both slopes.
constexpr std::array<std::string_view, 17> MINIMUM_PHASE_SCENARIOS {
    "band_routing",
    "band_routing_recover",
    "band_routing_glide",
    "neutral",
    "active",
    "automation",
    "neutral_delta",
    "neutral_silence",
    "recover_200",
    "recovery_automation_200",
    "recover_anti_phase",
    "recover_neutral_delta",
    "side_off_recovery",
    "solo_delta",
    "bypass_active",
    "crossover_glide",
    "full_band_active",
};
/// Workloads that run with every block pattern.
constexpr std::array<std::string_view, 7> EVERY_PATTERN_SCENARIOS {
    "band_routing_glide",
    "minimum_24_band_routing_glide",
    "neutral",
    "active",
    "automation",
    "minimum_24_active",
    "phase_switch",
};

/// Returns the semantic band field index without using either plugin's exposed host indices.
constexpr int bandParameter(const int band, const int field)
{
    return 3 + band * 6 + field;
}

/// Specifies matching per-band controls within the explicitly reported shared plain-unit domain.
std::vector<Setting> allBands(const int field, const double value)
{
    std::vector<Setting> result;
    result.reserve(4);
    for (int band = 0; band < 4; ++band) {
        result.push_back({.parameter = bandParameter(band, field), .value = value});
    }
    return result;
}

/// Copies a scenario into minimum-phase mode with a slope.
/// The crossovers shift the phase of everything they sum, so only silence and the dry bypass keep a known output.
Scenario inMinimumPhase(const Scenario& source, const double slope)
{
    auto result = source;
    result.name = fmt::format("minimum_{}_{}", slope > SLOPE_24 ? 48 : 24, source.name);
    append(result.settings, {{.parameter = PHASE, .value = MINIMUM_PHASE}, {.parameter = SLOPE, .value = slope}});
    const bool bypassed = std::ranges::any_of(source.settings, [](const Setting& setting) {
        return setting.parameter == BYPASS && setting.value >= 0.5;
    });
    if (source.oracle != Oracle::silence && source.signal != Signal::silence && !bypassed) {
        result.oracle = Oracle::none;
    }
    return result;
}

/// Switches the phase mode and the slope during playback, with recovery, Width, and a pan active.
/// The slope changes once in linear-phase mode, where it only takes effect with the next switch,
/// and the last switch follows a crossover change, so both modes start from the newest crossovers.
Scenario phaseSwitchScenario()
{
    auto settings = allBands(2, 0.5);
    append(settings, allBands(3, 100.0));
    settings.push_back({.parameter = bandParameter(2, 4), .value = 30.0});
    return {
        "phase_switch",
        settings,
        {
            {.frame = 3072, .settings = {{.parameter = PHASE, .value = MINIMUM_PHASE}}},
            {.frame = 6144, .settings = {{.parameter = SLOPE, .value = SLOPE_48}}},
            {.frame = 9216, .settings = {{.parameter = PHASE, .value = LINEAR_PHASE}}},
            {.frame = 12'288, .settings = {{.parameter = SLOPE, .value = SLOPE_24}}},
            {
                .frame = 13'312,
                .settings = {{.parameter = 0, .value = 300.0}, {.parameter = PHASE, .value = MINIMUM_PHASE}},
            },
            {
                .frame = 16'384,
                .settings = {{.parameter = 1, .value = 2000.0}, {.parameter = PHASE, .value = LINEAR_PHASE}},
            },
        },
    };
}

/// Defines all semantic controls independently of production parameter registries.
std::vector<ParameterSpec> parameters()
{
    std::vector<ParameterSpec> result;
    result.reserve(PARAMETER_COUNT);
    constexpr std::array cppCrossovers {"Low Crossover", "Mid Crossover", "High Crossover"};
    constexpr std::array frequencies {120.0, 1000.0, 6000.0};
    for (int index = 0; index < 3; ++index) {
        result.push_back({
            .cppName = cppCrossovers.at(static_cast<std::size_t>(index)),
            .rustName = fmt::format("Crossover {}", index + 1),
            .kind = Kind::frequency,
            .neutral = frequencies.at(static_cast<std::size_t>(index)),
        });
    }
    constexpr std::array bands {"Low", "Low Mid", "High Mid", "High"};
    constexpr std::array fields {"Mid", "Side", "Width", "Recover", "Pan", "Solo"};
    constexpr std::array kinds {Kind::gain, Kind::gain, Kind::width, Kind::recover, Kind::pan, Kind::toggle};
    for (std::size_t band = 0; band < bands.size(); ++band) {
        for (std::size_t field = 0; field < fields.size(); ++field) {
            result.push_back({
                .cppName = fmt::format("{}: {}", bands[band], fields[field]),
                .rustName = fmt::format("Band {} {}", band + 1, fields[field]),
                .kind = kinds[field],
                .neutral = field == 2 ? 1.0 : 0.0,
            });
        }
    }
    result.push_back({.cppName = "Output Gain", .rustName = "Output Gain", .kind = Kind::gain, .neutral = 0.0});
    result.push_back({.cppName = "Bypass", .rustName = "Bypass", .kind = Kind::toggle, .neutral = 0.0});
    result.push_back({.cppName = "Delta", .rustName = "Delta", .kind = Kind::toggle, .neutral = 0.0});
    result.push_back({.cppName = "Mono", .rustName = "Mono", .kind = Kind::toggle, .neutral = 0.0});
    result.push_back({.cppName = "Full Band: Mid", .rustName = "Full Band: Mid", .kind = Kind::gain, .neutral = 0.0});
    result.push_back({.cppName = "Full Band: Side", .rustName = "Full Band: Side", .kind = Kind::gain, .neutral = 0.0});
    result.push_back(
        {.cppName = "Full Band: Width", .rustName = "Full Band: Width", .kind = Kind::width, .neutral = 1.0}
    );
    result.push_back(phaseSpec(LINEAR_PHASE));
    result.push_back(slopeSpec());
    static_assert(SLOPE + 1 == FIRST_BAND_ROUTING);
    for (std::size_t band = 0; band < bands.size(); ++band) {
        for (const auto* name : BAND_ROUTING_NAMES) {
            result.push_back({
                .cppName = fmt::format("{}: {}", bands.at(band), name),
                .rustName = fmt::format("Band {} {}", band + 1, name),
                .kind = Kind::toggle,
            });
        }
    }
    if (result.size() != PARAMETER_COUNT) {
        throw std::runtime_error("Internal semantic parameter count differs from the specification");
    }
    return result;
}

/// Generates both fast smoke cases and the extended fixed-control and automation contracts,
/// then the minimum-phase copies of the selected ones and the switches between the modes.
std::vector<Scenario> scenarios()
{
    std::vector<Scenario> result {
        {"neutral", {}, {}, Oracle::delayed},
        {
            "active",
            {
                {.parameter = 0, .value = 180.0},
                {.parameter = 1, .value = 1200.0},
                {.parameter = 2, .value = 6500.0},
                {.parameter = 3, .value = -3.0},
                {.parameter = 4, .value = 2.0},
                {.parameter = 11, .value = 0.4},
                {.parameter = 12, .value = 75.0},
                {.parameter = 19, .value = -45.0},
                {.parameter = 26, .value = 1.0},
                {.parameter = OUTPUT_GAIN, .value = -2.0},
            },
        },
        {
            "automation",
            {},
            {
                {.frame = 4096,
                 .settings
                 = {{.parameter = 5, .value = 0.25},
                    {.parameter = 6, .value = 100.0},
                    {.parameter = 19, .value = 35.0},
                    {.parameter = OUTPUT_GAIN, .value = -3.0},},},
                {.frame = 8192,
                 .settings
                 = {{.parameter = 0, .value = 240.0},
                    {.parameter = 1, .value = 1800.0},
                    {.parameter = 2, .value = 8000.0},
                    {.parameter = 20, .value = 1.0},
                    {.parameter = DELTA, .value = 1.0},},},
                {.frame = 12'288, .settings = {{.parameter = BYPASS, .value = 1.0}, {.parameter = MONO, .value = 1.0}}},
                // The C++ plugin releases the minimum-phase recovery allpass at the first block after Recover has faded,
                // and the Rust plugin at that sample, so a block has to start there.
                {.frame = 12'288, .settings = {}, .afterGlide = true},
                {.frame = 16'384,
                 .settings
                 = {{.parameter = BYPASS, .value = 0.0},
                    {.parameter = DELTA, .value = 0.0},
                    {.parameter = MONO, .value = 0.0},
                    {.parameter = 5, .value = 1.0},
                    {.parameter = 20, .value = 0.0},},},
            },
        },
        {"output_gain", {{.parameter = OUTPUT_GAIN, .value = -6.0}}, {}, Oracle::gain},
        {"pan_left", allBands(4, -100.0), {}, Oracle::panLeft},
        {"pan_right", allBands(4, 100.0), {}, Oracle::panRight},
        {"final_mono", {{.parameter = MONO, .value = 1.0}}, {}, Oracle::mono},
        {"neutral_delta", {{.parameter = DELTA, .value = 1.0}}, {}, Oracle::silence},
        {"neutral_impulse", {}, {}, Oracle::delayed, Signal::impulse},
        {"neutral_silence", {}, {}, Oracle::delayed, Signal::silence},
        {"width_zero", allBands(2, 0.0)},
        {"width_double", allBands(2, 2.0)},
        {"recover_100", allBands(2, 0.25)},
        {"recover_150", allBands(2, 0.25)},
        {"recover_200", allBands(2, 0.25)},
        {"recovery_automation_200",
         allBands(2, 0.0),
         {{.frame = 4096, .settings = allBands(3, 100.0)},
          {.frame = 8192, .settings = allBands(3, RECOVER_COMMON_MAX_PERCENT)},
          {.frame = 12'288, .settings = allBands(3, 0.0)},},
         Oracle::none,
         Signal::antiPhase,},
        {"recover_anti_phase", allBands(2, 0.0), {}, Oracle::none, Signal::antiPhase},
        {"recover_neutral_delta", {{.parameter = DELTA, .value = 1.0}}, {}, Oracle::silence},
        {"recover_inverted", allBands(2, 0.4), {}, Oracle::none, Signal::inverted},
        {"recover_swapped", allBands(2, 0.4), {}, Oracle::none, Signal::swapped},
        {"mid_off_recovery", allBands(0, -60.0)},
        {"side_off_recovery", allBands(1, -60.0)},
        {
            "solo_delta",
            {
                {.parameter = bandParameter(1, 5), .value = 1.0},
                {.parameter = bandParameter(2, 5), .value = 1.0},
                {.parameter = bandParameter(1, 2), .value = 0.5},
                {.parameter = bandParameter(1, 3), .value = 100.0},
                {.parameter = DELTA, .value = 1.0},
            },
        },
        {
            "bypass_active",
            {{.parameter = bandParameter(0, 2), .value = 0.0},
             {.parameter = bandParameter(0, 3), .value = 100.0},
             {.parameter = OUTPUT_GAIN, .value = -12.0},
             {.parameter = DELTA, .value = 1.0},
             {.parameter = BYPASS, .value = 1.0},},
            {},
            Oracle::delayed,
        },
        {"custom_crossovers",
         {{.parameter = 0, .value = 70.0},
          {.parameter = 1, .value = 850.0},
          {.parameter = 2, .value = 10'000.0},
          {.parameter = 5, .value = 0.2},
          {.parameter = 6, .value = 100.0},
          {.parameter = 19, .value = -35.0},},},
        {"crossover_glide",
         {{.parameter = 5, .value = 0.2},
          {.parameter = 6, .value = 100.0},
          {.parameter = 9, .value = -6.0},
          {.parameter = 22, .value = 3.0},},
         {{.frame = 4096,
           .settings
           = {{.parameter = 0, .value = 40.0}, {.parameter = 1, .value = 500.0}, {.parameter = 2, .value = 3000.0}},},
          {.frame = 8192,
           .settings
           = {{.parameter = 0, .value = 900.0}, {.parameter = 1, .value = 5000.0}, {.parameter = 2, .value = 16'000.0}},},
          // The second change comes during the 20 ms glide of the first one at every sample rate.
          {.frame = 8492, .settings = {{.parameter = 0, .value = 200.0}, {.parameter = 1, .value = 1500.0}}},},},
        {"full_band_gain",
         {{.parameter = FULL_BAND_MID, .value = -6.0}, {.parameter = FULL_BAND_SIDE, .value = -6.0}},
         {},
         Oracle::gain,},
        {"full_band_width_zero", {{.parameter = FULL_BAND_WIDTH, .value = 0.0}}, {}, Oracle::mono},
        {"full_band_active",
         {{.parameter = FULL_BAND_MID, .value = -3.0},
          {.parameter = FULL_BAND_SIDE, .value = 4.0},
          {.parameter = FULL_BAND_WIDTH, .value = 1.5},
          {.parameter = bandParameter(1, 2), .value = 0.5},
          {.parameter = bandParameter(2, 4), .value = -40.0},},},
        {"full_band_automation",
         {},
         {{.frame = 4096,
           .settings = {{.parameter = FULL_BAND_MID, .value = -9.0}, {.parameter = FULL_BAND_WIDTH, .value = 0.5}},},
          {.frame = 8192,
           .settings = {{.parameter = FULL_BAND_SIDE, .value = 6.0}, {.parameter = FULL_BAND_WIDTH, .value = 2.0}},},
          {.frame = 12'288,
           .settings
           = {{.parameter = FULL_BAND_MID, .value = 0.0},
              {.parameter = FULL_BAND_SIDE, .value = 0.0},
              {.parameter = FULL_BAND_WIDTH, .value = 1.0},},},},},
    };
    for (auto& scenario : result) {
        if (scenario.name.starts_with("recover_") || scenario.name.ends_with("_off_recovery")) {
            auto recovery = RECOVER_COMMON_MAX_PERCENT;
            if (scenario.name == "recover_100") {
                recovery = 100.0;
            } else if (scenario.name == "recover_150") {
                recovery = 150.0;
            }
            append(scenario.settings, allBands(3, recovery));
        }
        if (scenario.name.ends_with("_off_recovery")) {
            append(scenario.settings, allBands(2, 0.0));
        }
    }
    result.push_back(allBandsSwapped({}));
    auto recovering = allBands(2, 0.4);
    append(recovering, allBands(3, RECOVER_COMMON_MAX_PERCENT));
    appendBandRoutingScenarios(result, {}, std::move(recovering));
    std::vector<Scenario> minimumPhase;
    for (const double slope : {SLOPE_24, SLOPE_48}) {
        for (const auto& scenario : result) {
            if (std::ranges::contains(MINIMUM_PHASE_SCENARIOS, scenario.name)) {
                minimumPhase.push_back(inMinimumPhase(scenario, slope));
            }
        }
    }
    result.insert(result.end(), minimumPhase.begin(), minimumPhase.end());
    result.push_back(phaseSwitchScenario());
    for (auto& scenario : result) {
        scenario.everyPattern = std::ranges::contains(EVERY_PATTERN_SCENARIOS, scenario.name);
    }
    return result;
}
}  // namespace

/// Swapping every complementary linear-phase band must reconstruct the delayed opposite channel.
Scenario allBandsSwapped(std::vector<Setting> settings)
{
    for (int band = 0; band < 4; ++band) {
        settings.push_back({.parameter = routingParameter(band, 0), .value = 1.0});
    }
    return {"band_swap_all", std::move(settings), {}, Oracle::swappedBands};
}

/// Compares asymmetric routing alone and with narrowed Side, then reverses switches inside the 20 ms glide.
/// Staggering the triplets makes each band exercise every field without always inverting both channels together.
void appendBandRoutingScenarios(
    std::vector<Scenario>& scenarios,
    std::vector<Setting> neutral,
    std::vector<Setting> recovering
)
{
    constexpr int swap = 0;
    constexpr int invertLeft = 1;
    constexpr int invertRight = 2;
    const std::vector<Setting> routing {
        {.parameter = routingParameter(0, swap), .value = 1.0},
        {.parameter = routingParameter(1, invertLeft), .value = 1.0},
        {.parameter = routingParameter(2, invertRight), .value = 1.0},
        {.parameter = routingParameter(3, swap), .value = 1.0},
        {.parameter = routingParameter(3, invertLeft), .value = 1.0},
    };
    append(neutral, routing);
    scenarios.emplace_back("band_routing", std::move(neutral));
    auto settled = recovering;
    append(settled, routing);
    scenarios.emplace_back("band_routing_recover", std::move(settled));

    std::vector<Setting> reversed;
    std::vector<Setting> reset;
    for (int band = 0; band < 4; ++band) {
        for (int field = swap; field <= invertRight; ++field) {
            const int parameter = routingParameter(band, field);
            const bool enabled = std::ranges::any_of(routing, [parameter](const Setting& setting) {
                return setting.parameter == parameter;
            });
            reversed.push_back({.parameter = parameter, .value = enabled ? 0.0 : 1.0});
            reset.push_back({.parameter = parameter, .value = 0.0});
        }
    }
    scenarios.push_back({
        "band_routing_glide",
        std::move(recovering),
        {
            {.frame = 4093, .settings = routing},
            {.frame = 4393, .settings = std::move(reversed)},
            {.frame = 4393, .settings = {}, .afterGlide = true},
            {.frame = 12'291, .settings = std::move(reset)},
        },
    });
}

/// Owns one case's explicit controls and events, leaving omitted controls at independently specified neutrality.
Scenario::Scenario(
    std::string caseName,
    std::vector<Setting> controls,
    std::vector<Event> automation,
    const Oracle expectation,
    const Signal source
) :
    name(std::move(caseName)),
    settings(std::move(controls)),
    events(std::move(automation)),
    oracle(expectation),
    signal(source)
{}

/// Describes the Phase choice of both products, which decides the latency and tail that the plugins report.
ParameterSpec phaseSpec(const double neutral)
{
    return {
        .cppName = "Phase",
        .rustName = "Phase",
        .kind = Kind::choice,
        .neutral = neutral,
        .choices = {"Linear", "Minimum"},
    };
}

/// Describes the Slope choice of both products, which acts in minimum-phase mode.
ParameterSpec slopeSpec()
{
    return {
        .cppName = "Slope",
        .rustName = "Slope",
        .kind = Kind::choice,
        .neutral = SLOPE_24,
        .choices = {"24 dB/oct", "48 dB/oct"},
    };
}

/// Describes both ImageControl plugins with matching mono and stereo buses.
Product imageControlProduct()
{
    return {
        .cppName = "ImageControl",
        .rustName = "ImageControl RS",
        .layouts = {{.inputs = 1, .outputs = 1}, {.inputs = 2, .outputs = 2}},
        .parameters = parameters(),
        .scenarios = scenarios(),
        .bypassParameter = BYPASS,
        .outputGainParameter = OUTPUT_GAIN,
        .phaseParameter = PHASE,
    };
}

/// Appends related plain-unit controls to a scenario without changing their explicit values.
void append(std::vector<Setting>& destination, const std::vector<Setting>& source)
{
    destination.insert(destination.end(), source.begin(), source.end());
}

}  // namespace esgrove::image_control::test
