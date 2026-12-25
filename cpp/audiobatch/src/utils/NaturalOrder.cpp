/// Implementation of the natural ordering.
/// Compares two names character by character, with runs of digits as numbers,
/// and maps the case of all letters with the system functions, because JUCE maps only ASCII letters.

#include "utils/NaturalOrder.h"

#include <juce_core/juce_core.h>

#include <compare>
#include <cstddef>
#include <cstdint>

#if JUCE_WINDOWS
#include <array>
#include <windows.h>
#else
#include <cwctype>
#include <xlocale.h>
#endif

namespace audiobatch::utils
{
namespace
{
/// The first character that is not ASCII.
constexpr juce::juce_wchar FIRST_NON_ASCII {0x80};
/// The dotted capital I of Turkish, whose lowercase form is the letter i.
/// The invariant case mapping of Windows leaves it unchanged, so it is mapped here on every platform.
constexpr juce::juce_wchar DOTTED_CAPITAL_I {0x130};

/// One run of ASCII digits, with the part that decides its value separated from the leading zeros.
struct DigitRun {
    /// The first digit after the leading zeros, borrowed from the compared text.
    juce::String::CharPointerType digits;
    /// Number of digits after the leading zeros.
    int length {0};
    /// Number of leading zeros.
    int zeros {0};
};

/// Kinds of characters in the order they sort in, whatever their code points are.
enum class CharacterRank : std::uint8_t {
    separator,
    punctuation,
    other,
};

/// Returns true for the digits that form numbers, which leaves out the digits of other scripts.
constexpr bool isAsciiDigit(const juce::juce_wchar character)
{
    return character >= '0' && character <= '9';
}

/// Returns true for the letters of the Latin alphabet without accents.
constexpr bool isAsciiLetter(const juce::juce_wchar character)
{
    return (character >= 'a' && character <= 'z') || (character >= 'A' && character <= 'Z');
}

/// Returns the kind of a character.
/// Separators come first, so that a folder stays together before its neighbors with longer names.
constexpr CharacterRank characterRank(const juce::juce_wchar character)
{
    if (character == '/' || character == '\\') {
        return CharacterRank::separator;
    }
    const auto isPunctuation = character < FIRST_NON_ASCII && !isAsciiDigit(character) && !isAsciiLetter(character);
    return isPunctuation ? CharacterRank::punctuation : CharacterRank::other;
}

/// Returns the lowercase form of a letter of any script, or the character itself when it has none.
/// Every letter maps to one character, so the dotted capital I becomes an i without a combining dot.
juce::juce_wchar toLowerCase(const juce::juce_wchar character)
{
    if (character < FIRST_NON_ASCII) {
        return character >= 'A' && character <= 'Z' ? character + ('a' - 'A') : character;
    }
    if (character == DOTTED_CAPITAL_I) {
        return 'i';
    }
#if JUCE_WINDOWS
    // A character outside the Basic Multilingual Plane is two UTF-16 units, which are mapped together.
    constexpr std::size_t maximumUnits {2};
    std::array<wchar_t, maximumUnits> wide {};
    juce::CharPointer_UTF16 writer(wide.data());
    writer.write(character);
    const auto length = static_cast<int>(writer.getAddress() - wide.data());
    auto lower = wide;
    const auto mapped = LCMapStringEx(
        LOCALE_NAME_INVARIANT, LCMAP_LOWERCASE, wide.data(), length, lower.data(), length, nullptr, nullptr, 0
    );
    return mapped == length ? juce::CharPointer_UTF16(lower.data()).getAndAdvance() : character;
#else
    // The C locale of the process maps only ASCII letters.
    static auto* const unicodeLocale = newlocale(LC_CTYPE_MASK, "en_US.UTF-8", nullptr);
    return static_cast<juce::juce_wchar>(towlower_l(static_cast<wint_t>(character), unicodeLocale));
#endif
}

/// Reads the digits at the start of the text and moves the text behind them.
DigitRun takeDigits(juce::String::CharPointerType& text)
{
    int zeros = 0;
    while (*text == '0') {
        ++text;
        ++zeros;
    }
    DigitRun run {.digits = text, .zeros = zeros};
    while (isAsciiDigit(*text)) {
        ++text;
        ++run.length;
    }
    return run;
}

/// Compares two runs of digits by value without parsing them, so long runs cannot overflow.
/// Fewer leading zeros come first between equal values.
std::strong_ordering compareDigitRuns(const DigitRun& first, const DigitRun& second)
{
    if (const auto ordering = first.length <=> second.length; ordering != 0) {
        return ordering;
    }
    if (const auto ordering = first.digits.compareUpTo(second.digits, first.length) <=> 0; ordering != 0) {
        return ordering;
    }
    return first.zeros <=> second.zeros;
}

/// Compares two characters by their kind, and those of one kind by their code point in lowercase.
std::strong_ordering compareCharacters(const juce::juce_wchar first, const juce::juce_wchar second)
{
    if (const auto ordering = characterRank(first) <=> characterRank(second); ordering != 0) {
        return ordering;
    }
    return first == second ? std::strong_ordering::equal : toLowerCase(first) <=> toLowerCase(second);
}
}  // namespace

/// Compares two names in natural order, ignoring case, so that "track 2" sorts before "Track 10".
/// Path separators sort first, then spaces and punctuation, digits, and letters.
/// Names that differ only in case are ordered by their code points, so only identical names compare equal.
std::strong_ordering compareNatural(const juce::String& first, const juce::String& second)
{
    auto firstText = first.getCharPointer();
    auto secondText = second.getCharPointer();
    while (!firstText.isEmpty() && !secondText.isEmpty()) {
        const auto ordering = isAsciiDigit(*firstText) && isAsciiDigit(*secondText)
            ? compareDigitRuns(takeDigits(firstText), takeDigits(secondText))
            : compareCharacters(firstText.getAndAdvance(), secondText.getAndAdvance());
        if (ordering != 0) {
            return ordering;
        }
    }
    if (firstText.isEmpty() != secondText.isEmpty()) {
        return firstText.isEmpty() ? std::strong_ordering::less : std::strong_ordering::greater;
    }
    return first.compare(second) <=> 0;
}
}  // namespace audiobatch::utils
