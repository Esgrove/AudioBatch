/// Tests that the embedded user guide is written whole and that a failure is reported, without opening a browser.

#include "BinaryData.h"
#include "gui/UserGuide.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/version.h"

#include <memory>

namespace audiobatch::tests
{
/// Exercises writing the guide of the Help menu.
class UserGuideTests final : public juce::UnitTest
{
public:
    /// Registers the suite for CTest discovery.
    UserGuideTests() : juce::UnitTest("User guide", "AudioBatch") {}

    /// Checks the written file, replacing an earlier copy, and a path that is no directory.
    void runTest() override
    {
        const TemporaryDirectory directory;
        const auto expected
            = directory.getChildFile("AudioBatch-User-Guide-" + juce::String(version::VERSION_NUMBER) + ".html");

        beginTest("The page replaces an earlier copy under the name of the version");
        expect(expected.replaceWithText("earlier"));
        const auto written = writeUserGuide(expected.getParentDirectory());
        expect(written.has_value() && *written == expected);
        const auto page = expected.loadFileAsString();
        expect(page.startsWith("<!DOCTYPE html>"));
        expectEquals(expected.getSize(), static_cast<juce::int64>(BinaryData::AudioBatchUserGuide_htmlSize));
        expect(page.contains("AudioBatch User Guide"));

        beginTest("A path that is no directory gives no file");
        expect(!writeUserGuide(expected).has_value());
    }
};

/// Creates the user guide suite without static test construction.
std::unique_ptr<juce::UnitTest> createUserGuideTests()
{
    return std::make_unique<UserGuideTests>();
}
}  // namespace audiobatch::tests
