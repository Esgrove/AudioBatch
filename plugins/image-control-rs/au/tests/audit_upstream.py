# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""
Check the pinned AudioUnitSDK sources that the native ImageControl RS component relies on.

This is an executable source audit, not a realtime-safety or behavioral test.
It fails when the pinned sources change, so a new SDK revision is requalified instead of assumed.
Run with uv run --script tests/audit_upstream.py --source <fetched-sdk-root>.
"""

from __future__ import annotations

import argparse
import hashlib
import pathlib
import re

SDK_REVISION = "bd98b31feff57a15989fcfab4cd86dc63382b1ac"
BLOBS = {
    "include/AudioUnitSDK/AUBase.h": "d8e4671e1b32990d89fddb48d606e6e2431119b8",
    "include/AudioUnitSDK/AUUtility.h": "9e3776a9a946d25b2e89e40d11e7014332f6b411",
    "src/AudioUnitSDK/AUBase.cpp": "914a02abec0456e9a00eaf70412579cfb1325cc0",
    "src/AudioUnitSDK/AUPlugInDispatch.cpp": "045f7cbfbe9d9dc8fcfd460d127a794a1abca916",
}


def read_pinned(root: pathlib.Path, relative: str, expected: str) -> str:
    """Verify Git blob identity so the audit cannot silently qualify another SDK source."""
    data = (root / relative).read_bytes()
    header = f"blob {len(data)}\0".encode()
    actual = hashlib.sha1(header + data, usedforsecurity=False).hexdigest()
    if actual != expected:
        message = f"{relative}: expected blob {expected}, got {actual}"
        raise AssertionError(message)
    return data.decode()


def function(source: str, signature: str) -> str:
    """Extract one top-level SDK function, keeping assertions scoped to it."""
    start = source.index(signature)
    opening = source.index("{", start)
    # SDK functions close with an unindented brace. Inner blocks are indented.
    closing = source.index("\n}", opening)
    return source[opening : closing + 2]


def require(pattern: str, source: str, reason: str) -> None:
    """Fail closed when a pinned source contract is absent."""
    if re.search(pattern, source, re.DOTALL) is None:
        raise AssertionError(reason)


def audit(root: pathlib.Path) -> None:
    """Check the entry lock, parameter scheduling, and state paths that the component's overrides depend on."""
    sources = {relative: read_pinned(root, relative, blob) for relative, blob in BLOBS.items()}
    header = sources["include/AudioUnitSDK/AUBase.h"]
    utility = sources["include/AudioUnitSDK/AUUtility.h"]
    base = sources["src/AudioUnitSDK/AUBase.cpp"]
    dispatch = sources["src/AudioUnitSDK/AUPlugInDispatch.cpp"]

    require(r"AUMutex\* mAUMutex\{ nullptr \};", header, "The SDK entry mutex must default to null")
    require(
        r"if \(mMutex != nullptr\) \{\s*mMutex->lock\(\);", utility, "AUEntryGuard must lock only an installed mutex"
    )
    require(
        r"AUInstanceGuard\(void\* self\) : mGuard\(AUInstance\(self\)->GetMutex\(\)\)",
        dispatch,
        "Entry guard source changed",
    )
    print("PASS entry points lock only a mutex that SetMutex installs, and the component installs none")

    schedule = function(base, "OSStatus AUBase::ScheduleParameter(")
    require(
        r"AUSDK_RT_UNSAFE\(mParamEventList\.push_back\(pe\)\)", schedule, "ScheduleParameter allocation audit changed"
    )
    print("PASS the SDK's ScheduleParameter still appends to a vector, which the component's override replaces")

    require(
        r"case kAudioUnitProperty_ClassInfo: \{\s*CFPropertyListRef plist = nullptr;\s*result = SaveState\(&plist\);",
        base,
        "ClassInfo save path changed",
    )
    require(
        r"result = RestoreState\(Deserialize<CFPropertyListRef>\(inData\)\);", base, "ClassInfo restore path changed"
    )
    print("PASS class-info save and restore reach the component's overrides without an initialization check")

    render = function(base, "OSStatus AUBase::DoRender(")
    require(r"inFramesToProcess > mMaxFramesPerSlice", render, "Oversized slice check changed")
    print(f"PASS source identity and audit assertions for AudioUnitSDK {SDK_REVISION}")


def main() -> None:
    """Parse the explicit fetched source path without fetching, installing, or editing any dependency."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-s", "--source", type=pathlib.Path, required=True, help="Pinned fetched AudioUnitSDK root")
    options = parser.parse_args()
    audit(options.source.resolve(strict=True))


if __name__ == "__main__":
    main()
