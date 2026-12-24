/// Returns the user guide of MS Control from the page that `cargo xtask guides` builds and CMake embeds.

#include "MSControlGuide.h"

#include "BuildInfo.h"
#include "MSControlGuideData.h"
#include "plugin-shared/ui/UserGuide.h"

#include <cstddef>

namespace esgrove::ms_control
{
/// Returns the embedded guide with the name and version of the plugin.
plugin_shared::UserGuide userGuide()
{
    return {
        .name = JucePlugin_Name,
        .version = build_info::VERSION,
        .page = {
            MSControlGuideData::MSControlUserGuide_html,
            static_cast<std::size_t>(MSControlGuideData::MSControlUserGuide_htmlSize),
        },
    };
}
}  // namespace esgrove::ms_control
