/// Shares LegacyCodePageCategory, a std::error_category whose messages are Windows-1252 bytes,
/// as the MSVC standard library returns them on a Windows install without English system messages.
/// Both plugins' preset library tests use it to check how system error text reaches the user.

#pragma once

#include <system_error>

#include <string>

namespace esgrove::plugin_shared::test
{
/// Describes error 5 as French "Accès refusé." in Windows-1252, which is not valid UTF-8,
/// and error 2 as plain ASCII, which is.
class LegacyCodePageCategory final : public std::error_category
{
public:
    /// Names the category for diagnostics.
    [[nodiscard]] const char* name() const noexcept override
    {
        return "legacy-code-page";
    }

    /// Returns the Windows-1252 bytes of a localized message, or an ASCII one.
    [[nodiscard]] std::string message(const int condition) const override
    {
        return condition == 5 ? std::string("Acc\xe8s refus\xe9.") : std::string("File not found.");
    }
};

/// Returns the category, which lives for the whole program as std::error_code requires.
inline const LegacyCodePageCategory& legacyCodePageCategory()
{
    static const LegacyCodePageCategory category;
    return category;
}
}  // namespace esgrove::plugin_shared::test
