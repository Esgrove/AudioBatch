/// macOS implementation of the native appearance that matches the theme preference.

#include "gui/Theme.h"
#import <AppKit/AppKit.h>

namespace audiobatch
{
/// Gives the title bars, the menu bar menus, and the native dialogs the appearance of the preference.
/// The system preference removes the override, so they follow the system again.
/// Does nothing before the application object exists.
void applyNativeAppearance(const ThemePreference preference)
{
    switch (preference) {
        case ThemePreference::system:
            [NSApp setAppearance:nil];
            break;
        case ThemePreference::dark:
            [NSApp setAppearance:[NSAppearance appearanceNamed:NSAppearanceNameDarkAqua]];
            break;
        case ThemePreference::light:
            [NSApp setAppearance:[NSAppearance appearanceNamed:NSAppearanceNameAqua]];
            break;
    }
}
}  // namespace audiobatch
