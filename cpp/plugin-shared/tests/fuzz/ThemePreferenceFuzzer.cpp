/// ThemePreferenceFuzzer,
/// the libFuzzer harness of the text format of the theme preference file that both plugins share.
/// Each input is the bytes of a preference file, as an editor reads them from the user's folder,
/// where another program or a damaged disk may have left anything.
/// Every input must select a theme, and the text written for that theme must select it again.

#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"

#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <span>
#include <string>

namespace esgrove::plugin_shared::fuzz
{
namespace
{
/// Parses one input as a preference file,
/// and aborts when the theme it selects does not survive being written and parsed again.
void fuzzThemePreference(const std::span<const std::uint8_t> input)
{
    const std::string bytes(input.begin(), input.end());
    const Theme theme = themeFromPreferenceText(bytes);
    const std::string written = themePreferenceText(theme).toStdString();
    if (themeFromPreferenceText(written) != theme) {
        std::abort();
    }
    // A written preference must also win over the input when it comes first.
    if (themeFromPreferenceText(written + bytes) != theme) {
        std::abort();
    }
}
}  // namespace
}  // namespace esgrove::plugin_shared::fuzz

extern "C" int LLVMFuzzerTestOneInput(const std::uint8_t* data, std::size_t size);

/// libFuzzer entry point, called once for each generated input.
extern "C" int LLVMFuzzerTestOneInput(const std::uint8_t* data, const std::size_t size)
{
    esgrove::plugin_shared::fuzz::fuzzThemePreference({data, size});
    return 0;
}
