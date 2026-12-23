/// Declares the helpers the MS Control editor test suites share:
/// finding controls by their component id in the content and in Settings,
/// reading and setting parameters as a host would, opening the scope, and the check of a tidy layout.

#pragma once

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <vector>

namespace esgrove::ms_control::test
{
/// Returns the content child with the given component id, cast to the expected type, or nullptr.
template<typename Control>
Control* control(MSControlEditor& editor, const juce::String& componentId)
{
    return dynamic_cast<Control*>(editor.getContent().findChildWithID(componentId));
}

/// Returns the descendant of a component with the given component id, searching every level, or nullptr.
inline juce::Component* findDescendant(const juce::Component& parent, const juce::String& componentId)
{
    std::vector<juce::Component*> pending(parent.getChildren().begin(), parent.getChildren().end());
    while (!pending.empty()) {
        auto* component = pending.back();
        pending.pop_back();
        if (component->getComponentID() == componentId) {
            return component;
        }
        pending.insert(pending.end(), component->getChildren().begin(), component->getChildren().end());
    }
    return nullptr;
}

/// Opens Settings unless they are open,
/// and returns the control of the panel with the given component id, cast to the expected type, or nullptr.
template<typename Control>
Control* settingsControl(MSControlEditor& editor, const juce::String& componentId)
{
    if (!editor.getSettingsPanel().has_value()) {
        editor.openSettings();
    }
    const auto panel = editor.getSettingsPanel();
    return panel.has_value() ? dynamic_cast<Control*>(findDescendant(panel->get(), componentId)) : nullptr;
}

/// Returns the plain value of a parameter.
inline float plainValue(const juce::RangedAudioParameter& parameter)
{
    return parameter.convertFrom0to1(parameter.getValue());
}

/// Sets a parameter to a plain value as the host would.
inline void setPlainValue(MSControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Opens or closes the scope as its disclosure does.
inline void setScopeShown(MSControlProcessor& processor, const bool shown)
{
    processor.getEditorState().setProperty(SHOW_STEREO_SCOPE_PROPERTY, shown, nullptr);
}

/// Expects every visible content child to lie within the content and no two of them to overlap,
/// apart from the backdrop of the Bands card, which lies behind the card's controls.
inline void expectTidyLayout(MSControlEditor& editor)
{
    const auto& content = editor.getContent();
    std::vector<juce::Component*> visible;
    for (auto* child : content.getChildren()) {
        if (child->isVisible() && !child->getBounds().isEmpty() && child->getComponentID() != "bands-card") {
            visible.push_back(child);
        }
    }
    for (std::size_t first = 0; first < visible.size(); ++first) {
        EXPECT_TRUE(content.getLocalBounds().contains(visible[first]->getBounds()))
            << visible[first]->getTitle() << visible[first]->getComponentID() << " at "
            << visible[first]->getBounds().toString() << " in " << content.getLocalBounds().toString();
        for (std::size_t second = first + 1; second < visible.size(); ++second) {
            EXPECT_FALSE(visible[first]->getBounds().intersects(visible[second]->getBounds()))
                << visible[first]->getTitle() << visible[first]->getComponentID() << " overlaps "
                << visible[second]->getTitle() << visible[second]->getComponentID();
        }
    }
}
}  // namespace esgrove::ms_control::test
