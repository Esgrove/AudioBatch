/// Includes Direct3D 11 without the macros of windows.h that break C++ code, and names the COM pointer it is used with.

#pragma once

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif

#include <dxgi1_3.h>
#include <wrl/client.h>

#include <d3d11.h>

// rpcndr.h defines this name, which JUCE uses for a member.
#undef small

namespace esgrove::plugin_shared
{
/// Owns one reference to a COM object.
template<typename Interface>
using ComPtr = Microsoft::WRL::ComPtr<Interface>;
}  // namespace esgrove::plugin_shared
