/// Shares PresetWorkflowTest, ImageControl's preset workflow fixture,
/// with the shared toolbar accessor and event helpers.

#pragma once

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/tests/PresetWorkflowTestSupport.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/ProcessingToolbarContent.h"
#include "ProcessingState.h"
#include "UserPresets.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <utility>

namespace esgrove::image_control::test
{
using plugin_shared::test::expectPresetMenuEnabled;
using plugin_shared::test::PresetWorkflowTestAccess;
using plugin_shared::test::pumpPresetEvents;
using plugin_shared::test::waitForPreset;

/// Owns isolated library storage and the real processor before constructing its toolbar.
/// Helpers run on the message thread, outside realtime processing, and join workers before deleting storage.
class PresetWorkflowTest : public testing::Test
{
public:
    /// Creates a real preset and atomically loads its durable provenance into the current comparison slot.
    UserPreset saveAndLoad(const juce::String& name = "Stored identity")
    {
        auto sound = processor.getSoundSnapshot();
        sound.at(OUTPUT_GAIN_ID) = -9.0F;
        auto preset = library.saveAs(name, sound);
        EXPECT_TRUE(preset.has_value());
        if (!preset) {
            return {};
        }
        EXPECT_TRUE(processor.loadUserPreset(*preset, processor.getHistory().generation(), 0));
        return *preset;
    }

    /// Returns durable provenance only after reporting an explicit test failure when it is absent.
    PresetProvenance provenance() const
    {
        const auto result = processor.getPresetProvenance();
        if (!result) {
            ADD_FAILURE() << "Expected persistent preset provenance";
            return {};
        }
        return *result;
    }

    /// Returns the exact transient revision only after checking that the production binding exists.
    UserPreset selection() const
    {
        const auto result = processor.getSelectedUserPreset();
        if (!result) {
            ADD_FAILURE() << "Expected an exact library preset binding";
            return {};
        }
        return *result;
    }

    /// Saves and restores the same host state, deliberately invalidating the session-only file binding.
    void restore()
    {
        juce::MemoryBlock state;
        processor.getStateInformation(state);
        processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    }

    /// Builds the real toolbar with injected storage and waits for its independent initial scan.
    void openToolbar()
    {
        toolbar = std::make_unique<plugin_shared::ProcessingToolbar>(
            processor, directory, plugin_shared::PresetDialogPresentation::nonRendering
        );
        toolbar->setSize(744, plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
        waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    }

    /// Changes sound via host automation, which does not create local undo entries.
    void setOutput(const float value)
    {
        auto* output = processor.getParameters().getParameter(OUTPUT_GAIN_ID);
        ASSERT_NE(output, nullptr);
        output->setValueNotifyingHost(output->convertTo0to1(value));
        if (toolbar) {
            toolbar->refresh();
        }
    }

    /// Types through the actual overlay and waits for JUCE's posted text-change callback before continuing.
    void enterName(const juce::String& name) const
    {
        auto* input = PresetWorkflowTestAccess(*toolbar).nameInput();
        ASSERT_NE(input, nullptr);
        ASSERT_TRUE(input->isVisible());
        input->setText(name);
        waitForPreset(*toolbar, [&] { return PresetWorkflowTestAccess(*toolbar).draft() == name; });
    }

    /// Sends Return through TextEditor so its posted callback, rather than a test-only commit, handles the draft.
    void acceptName() const
    {
        auto* input = PresetWorkflowTestAccess(*toolbar).nameInput();
        ASSERT_NE(input, nullptr);
        ASSERT_TRUE(input->isVisible());
        EXPECT_TRUE(input->keyPressed(juce::KeyPress(juce::KeyPress::returnKey)));
        waitForPreset(*toolbar, [&] {
            return !input->isVisible() || PresetWorkflowTestAccess(*toolbar).nameError().isNotEmpty();
        });
    }

    /// Sends Escape through TextEditor's asynchronous cancellation callback.
    void cancelName() const
    {
        auto* input = PresetWorkflowTestAccess(*toolbar).nameInput();
        ASSERT_NE(input, nullptr);
        ASSERT_TRUE(input->isVisible());
        EXPECT_TRUE(input->keyPressed(juce::KeyPress(juce::KeyPress::escapeKey)));
        waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).hasDraft(); });
    }

    /// Accepts a real owned confirmation through its button callback, then pumps its asynchronous completion.
    void acceptDialog() const
    {
        const juce::Component::SafePointer<juce::AlertWindow> dialog(PresetWorkflowTestAccess(*toolbar).dialog());
        ASSERT_NE(dialog, nullptr);
        auto* accept = dialog->getButton(0);
        ASSERT_NE(accept, nullptr);
        accept->onClick();
        waitForPreset(*toolbar, [&] { return dialog == nullptr; });
    }

    /// Processor and library schema outlive the toolbar's joined worker.
    ImageControlProcessor processor;
    /// Unique scratch library, never production storage.
    juce::File directory {
        juce::File::getSpecialLocation(juce::File::tempDirectory)
            .getChildFile("ImageControl-PresetWorkflow-" + juce::Uuid().toString()),
    };
    /// Synchronous second library instance used to exercise real optimistic revision checks.
    UserPresets library {processor.getParameters(), directory};
    /// Public production toolbar, destroyed before its processor and schema.
    std::unique_ptr<plugin_shared::ProcessingToolbar> toolbar;

protected:
    /// Joins filesystem jobs before removing only this fixture's uniquely owned directory.
    void TearDown() override
    {
        toolbar.reset();
        EXPECT_TRUE(directory.deleteRecursively());
    }
};
}  // namespace esgrove::image_control::test
