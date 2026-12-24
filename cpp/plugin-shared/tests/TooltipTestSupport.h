/// Shares the check of an editor's tooltips between the editor tests of both plugins.

#pragma once

#include "plugin-shared/ui/TooltipOverlay.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <vector>

namespace esgrove::plugin_shared::test
{
/// Returns the tooltip that the pointer finds over a component: its own, or that of its nearest parent with one.
inline juce::String tooltipOver(const juce::Component& root, juce::Component& component)
{
    for (auto* owner = &component; owner != nullptr && owner != &root; owner = owner->getParentComponent()) {
        if (auto* client = dynamic_cast<juce::TooltipClient*>(owner)) {
            if (auto tooltip = client->getTooltip(); tooltip.isNotEmpty()) {
                return tooltip;
            }
        }
    }
    return {};
}

/// Rests a still pointer over a component,
/// and expects the bubble of its tooltip to have room for the whole text inside the root.
inline void expectTooltipFits(juce::Component& root, juce::Component& component)
{
    constexpr double restSeconds {10.0};
    TooltipOverlay overlay(root);
    const TooltipPointer pointer {
        .screenPosition = component.localPointToGlobal(component.getLocalBounds().getCentre()).toFloat(),
        .componentUnderPointer = &component,
    };
    overlay.advance(restSeconds, pointer);
    overlay.advance(restSeconds, pointer);
    ASSERT_TRUE(overlay.isVisible()) << component.getTitle();
    // The overlay shrinks a bubble that is larger than the root to its size.
    EXPECT_LT(overlay.getWidth(), root.getWidth()) << overlay.getShownText();
    EXPECT_LT(overlay.getHeight(), root.getHeight()) << overlay.getShownText();
}

/// Expects every shown slider, button, and list below a component to have a tooltip that fits inside the root,
/// and returns how many it found. The parts of a slider and of a list belong to it.
inline int expectControlTooltips(juce::Component& root, const juce::Component& parent)
{
    int found = 0;
    std::vector<juce::Component*> pending(parent.getChildren().begin(), parent.getChildren().end());
    while (!pending.empty()) {
        auto* const child = pending.back();
        pending.pop_back();
        if (!child->isVisible() || child->getBounds().isEmpty()) {
            continue;
        }
        const bool isControl = dynamic_cast<juce::Slider*>(child) != nullptr
            || dynamic_cast<juce::Button*>(child) != nullptr || dynamic_cast<juce::ComboBox*>(child) != nullptr;
        if (!isControl) {
            pending.insert(pending.end(), child->getChildren().begin(), child->getChildren().end());
            continue;
        }
        ++found;
        if (tooltipOver(root, *child).isEmpty()) {
            ADD_FAILURE() << "No tooltip: " << child->getTitle() << " " << child->getName() << " "
                          << child->getComponentID();
            continue;
        }
        expectTooltipFits(root, *child);
    }
    return found;
}
}  // namespace esgrove::plugin_shared::test
