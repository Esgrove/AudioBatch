/// Returns the user guide of ImageControl from the page that `cargo xtask guides` builds and CMake embeds.

#include "ImageControlGuide.h"

#include "BuildInfo.h"
#include "ImageControlGuideData.h"
#include "plugin-shared/ui/UserGuide.h"

#include <cstddef>

namespace esgrove::image_control
{
/// Returns the embedded guide with the name and version of the plugin.
plugin_shared::UserGuide userGuide()
{
    return {
        .name = JucePlugin_Name,
        .version = build_info::VERSION,
        .page = {
            ImageControlGuideData::ImageControlUserGuide_html,
            static_cast<std::size_t>(ImageControlGuideData::ImageControlUserGuide_htmlSize),
        },
    };
}
}  // namespace esgrove::image_control
