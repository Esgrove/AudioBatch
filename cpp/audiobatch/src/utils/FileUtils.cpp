/// Implementation of file system helpers and default browse-folder selection.
/// Revealing several files groups them by parent folder, one file manager window per folder, up to a limit.
/// Moving to the trash uses the shell's IFileOperation on Windows,
/// with a progress sink that refuses deletes the shell would perform permanently,
/// and juce::File::moveToTrash elsewhere.

#include "utils/FileUtils.h"

#include "utils/Log.h"
#include "utils/StringFormat.h"
#include <string_view>
#include <system_error>

#include <algorithm>
#include <cstdint>
#include <expected>
#include <filesystem>
#include <memory>
#include <optional>
#include <utility>
#if !JUCE_WINDOWS
#include <CoreFoundation/CoreFoundation.h>
#include <sys/stat.h>
#include <type_traits>
#endif

#if JUCE_WINDOWS
#include <juce_core/native/juce_BasicNativeHeaders.h>

#include <shobjidl.h>

#if JUCE_MSVC
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "uuid.lib")
#endif
#endif

namespace audiobatch::utils
{
namespace
{
/// Start of the hidden name of the file that probes a folder for hard link support.
constexpr std::string_view HARD_LINK_PROBE_PREFIX {".audiobatch_probe"};
/// Highest number tried when a hidden backup or recovery name is already occupied.
constexpr int MAXIMUM_BACKUP_INDEX {1000};
/// How long the background thread waits to reap the `open -R` process that reveals files in Finder.
[[maybe_unused]] constexpr int REVEAL_PROCESS_TIMEOUT_MS {10'000};
#if !JUCE_WINDOWS
/// Converts POSIX seconds to the high resolution timestamp used for identity checks.
constexpr std::int64_t NANOSECONDS_PER_SECOND {1'000'000'000};
#endif

/// An approved output retained under an exclusively claimed backup entry.
struct OutputBackup {
    juce::File file;
    std::optional<FileIdentity> identity;
};

#if !JUCE_WINDOWS
/// Releases a Core Foundation object when its owning pointer goes out of scope.
struct CoreFoundationReleaser {
    /// Releases the object, which the owning pointer only passes when it holds one.
    void operator()(const void* object) const noexcept
    {
        CFRelease(object);
    }
};

/// Owning pointer to a Core Foundation object of the given reference type.
template<typename Reference>
using CoreFoundationPointer = std::unique_ptr<std::remove_pointer_t<Reference>, CoreFoundationReleaser>;
#endif

#if JUCE_WINDOWS
/// Closes a Windows handle when its owning pointer goes out of scope.
struct HandleCloser {
    /// Closes the handle, which the owning pointer only passes when it holds one.
    void operator()(void* handle) const noexcept
    {
        CloseHandle(handle);
    }
};

/// Owning pointer to a Windows handle, null without one.
using OwnedHandle = std::unique_ptr<void, HandleCloser>;

/// Releases a COM interface when its owning pointer goes out of scope.
struct ComReleaser {
    /// Releases the interface, ignoring null pointers.
    void operator()(IUnknown* object) const noexcept
    {
        if (object != nullptr) {
            object->Release();
        }
    }
};

/// Progress sink that aborts a delete the shell would perform permanently instead of recycling it.
/// Drives without a recycle bin, such as network shares and some removable drives,
/// delete for good even with FOF_ALLOWUNDO, without a prompt when FOF_NOCONFIRMATION is set.
/// The sink lives on the stack for the duration of one operation, so reference counting is a no-op.
class RecycleOnlyProgressSink final : public IFileOperationProgressSink
{
public:
    // IUnknown
    /// Returns this object for IUnknown and IFileOperationProgressSink.
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID interfaceId, void** object) override
    {
        if (object == nullptr) {
            return E_POINTER;
        }

        if (interfaceId == __uuidof(IUnknown) || interfaceId == __uuidof(IFileOperationProgressSink)) {
            *object = static_cast<IFileOperationProgressSink*>(this);
            return S_OK;
        }

        *object = nullptr;
        return E_NOINTERFACE;
    }

    /// Does nothing, because the sink is owned by the stack frame that runs the operation.
    ULONG STDMETHODCALLTYPE AddRef() override
    {
        return 1;
    }

    /// Does nothing, because the sink is owned by the stack frame that runs the operation.
    ULONG STDMETHODCALLTYPE Release() override
    {
        return 1;
    }

    // IFileOperationProgressSink, kept in the lifecycle order of the interface.
    /// Accepts the start of the operations.
    HRESULT STDMETHODCALLTYPE StartOperations() override
    {
        return S_OK;
    }

    /// Accepts the end of the operations.
    HRESULT STDMETHODCALLTYPE FinishOperations(HRESULT /*result*/) override
    {
        return S_OK;
    }

    /// Accepts renames, which this operation does not perform.
    HRESULT STDMETHODCALLTYPE PreRenameItem(DWORD /*flags*/, IShellItem* /*item*/, LPCWSTR /*newName*/) override
    {
        return S_OK;
    }

    /// Accepts renames, which this operation does not perform.
    HRESULT STDMETHODCALLTYPE PostRenameItem(
        DWORD /*flags*/,
        IShellItem* /*item*/,
        LPCWSTR /*newName*/,
        HRESULT /*result*/,
        IShellItem* /*newItem*/
    ) override
    {
        return S_OK;
    }

    /// Accepts moves, which this operation does not perform.
    HRESULT STDMETHODCALLTYPE PreMoveItem(
        DWORD /*flags*/,
        IShellItem* /*item*/,
        IShellItem* /*destinationFolder*/,
        LPCWSTR /*newName*/
    ) override
    {
        return S_OK;
    }

    /// Accepts moves, which this operation does not perform.
    HRESULT STDMETHODCALLTYPE PostMoveItem(
        DWORD /*flags*/,
        IShellItem* /*item*/,
        IShellItem* /*destinationFolder*/,
        LPCWSTR /*newName*/,
        HRESULT /*result*/,
        IShellItem* /*newItem*/
    ) override
    {
        return S_OK;
    }

    /// Accepts copies, which this operation does not perform.
    HRESULT STDMETHODCALLTYPE PreCopyItem(
        DWORD /*flags*/,
        IShellItem* /*item*/,
        IShellItem* /*destinationFolder*/,
        LPCWSTR /*newName*/
    ) override
    {
        return S_OK;
    }

    /// Accepts copies, which this operation does not perform.
    HRESULT STDMETHODCALLTYPE PostCopyItem(
        DWORD /*flags*/,
        IShellItem* /*item*/,
        IShellItem* /*destinationFolder*/,
        LPCWSTR /*newName*/,
        HRESULT /*result*/,
        IShellItem* /*newItem*/
    ) override
    {
        return S_OK;
    }

    /// Aborts the delete when the shell will not recycle the item.
    HRESULT STDMETHODCALLTYPE PreDeleteItem(const DWORD flags, IShellItem* /*item*/) override
    {
        if ((flags & static_cast<DWORD>(TSF_DELETE_RECYCLE_IF_POSSIBLE)) == 0) {
            refusedPermanentDelete = true;
            return E_ABORT;
        }

        return S_OK;
    }

    /// Accepts the outcome of a delete.
    HRESULT STDMETHODCALLTYPE
        PostDeleteItem(DWORD /*flags*/, IShellItem* /*item*/, HRESULT /*result*/, IShellItem* /*newItem*/) override
    {
        return S_OK;
    }

    /// Accepts new items, which this operation does not create.
    HRESULT STDMETHODCALLTYPE
        PreNewItem(DWORD /*flags*/, IShellItem* /*destinationFolder*/, LPCWSTR /*newName*/) override
    {
        return S_OK;
    }

    /// Accepts new items, which this operation does not create.
    HRESULT STDMETHODCALLTYPE PostNewItem(
        DWORD /*flags*/,
        IShellItem* /*destinationFolder*/,
        LPCWSTR /*newName*/,
        LPCWSTR /*templateName*/,
        DWORD /*fileAttributes*/,
        HRESULT /*result*/,
        IShellItem* /*newItem*/
    ) override
    {
        return S_OK;
    }

    /// Ignores progress updates.
    HRESULT STDMETHODCALLTYPE UpdateProgress(UINT /*workTotal*/, UINT /*workSoFar*/) override
    {
        return S_OK;
    }

    /// Ignores timer changes.
    HRESULT STDMETHODCALLTYPE ResetTimer() override
    {
        return S_OK;
    }

    /// Ignores timer changes.
    HRESULT STDMETHODCALLTYPE PauseTimer() override
    {
        return S_OK;
    }

    /// Ignores timer changes.
    HRESULT STDMETHODCALLTYPE ResumeTimer() override
    {
        return S_OK;
    }

    /// True when a delete was aborted because the shell would not have recycled the item.
    bool refusedPermanentDelete {false};
};

/// Owning pointer to a COM interface, which releases the interface when it goes out of scope.
template<typename Interface>
using ComPointer = std::unique_ptr<Interface, ComReleaser>;

/// Moves the file or folder to the recycle bin through IFileOperation,
/// refusing to delete it when the drive has no recycle bin.
/// IFileOperation requires a single-threaded apartment,
/// so the calling thread is initialized for one when it has no apartment yet,
/// and the move fails on a thread that already joined the multithreaded apartment.
bool moveToRecycleBin(const juce::File& file)
{
    const auto apartmentResult = CoInitializeEx(
        nullptr, static_cast<DWORD>(COINIT_APARTMENTTHREADED) | static_cast<DWORD>(COINIT_DISABLE_OLE1DDE)
    );

    if (FAILED(apartmentResult)) {
        logError("Could not initialize COM to move {} to the recycle bin", file.getFullPathName().quoted());
        return false;
    }
    // Declared before the interfaces, so they are released before the apartment is torn down.
    const juce::ScopeGuard uninitializeApartment {[] { CoUninitialize(); }};

    ComPointer<IFileOperation> operation;
    constexpr DWORD classContexts = static_cast<DWORD>(CLSCTX_INPROC_SERVER) | static_cast<DWORD>(CLSCTX_INPROC_HANDLER)
        | static_cast<DWORD>(CLSCTX_LOCAL_SERVER) | static_cast<DWORD>(CLSCTX_REMOTE_SERVER);
    if (FAILED(CoCreateInstance(
            CLSID_FileOperation, nullptr, classContexts, __uuidof(IFileOperation), std::out_ptr<void*>(operation)
        )))
    {
        return false;
    }

    ComPointer<IShellItem> item;
    const auto path = file.getFullPathName().replaceCharacter('/', '\\');
    if (FAILED(SHCreateItemFromParsingName(
            path.toWideCharPointer(), nullptr, __uuidof(IShellItem), std::out_ptr<void*>(item)
        )))
    {
        return false;
    }

    RecycleOnlyProgressSink progressSink;
    DWORD adviseCookie = 0;
    if (FAILED(operation->SetOperationFlags(FOF_ALLOWUNDO | FOF_NOERRORUI | FOF_SILENT | FOF_NOCONFIRMATION))
        || FAILED(operation->Advise(&progressSink, &adviseCookie)))
    {
        return false;
    }
    // Declared after the sink, so the operation stops calling it before the sink goes out of scope.
    const juce::ScopeGuard unadvise {[&operation, adviseCookie] { operation->Unadvise(adviseCookie); }};

    const auto deleted
        = SUCCEEDED(operation->DeleteItem(item.get(), nullptr)) && SUCCEEDED(operation->PerformOperations());
    BOOL anyAborted = FALSE;
    const auto abortQueried = SUCCEEDED(operation->GetAnyOperationsAborted(&anyAborted));

    if (progressSink.refusedPermanentDelete) {
        logError(
            "Did not move {} to the recycle bin, because its drive would delete it permanently",
            file.getFullPathName().quoted()
        );
    }

    return deleted && abortQueried && anyAborted == FALSE && !progressSink.refusedPermanentDelete && !file.exists();
}
#endif

/// Converts a JUCE path without losing native Unicode characters.
std::filesystem::path nativePath(const juce::File& file)
{
#if JUCE_WINDOWS
    return {file.getFullPathName().toWideCharPointer()};
#else
    return {file.getFullPathName().toRawUTF8()};
#endif
}

/// Returns one spelling for every path that the file system takes for the same name.
/// The usual Windows and macOS file systems ignore the case of all letters,
/// while juce::String only maps ASCII letters, because it follows the C locale.
/// Windows maps with the rules that NTFS uses, and macOS also ignores how accents are composed.
juce::String fileNameKey(const std::filesystem::path& path)
{
#if JUCE_WINDOWS
    auto text = path.wstring();
    const auto length = static_cast<int>(text.size());
    if (LCMapStringEx(
            LOCALE_NAME_INVARIANT, LCMAP_UPPERCASE, text.data(), length, text.data(), length, nullptr, nullptr, 0
        )
        == 0)
    {
        logWarn("Could not map the case of {}", juce::String(path.c_str()).quoted());
    }
    return {text.c_str()};
#else
    const auto text = juce::String::fromUTF8(path.c_str());
    const CoreFoundationPointer<CFStringRef> original(text.toCFString());
    const CoreFoundationPointer<CFMutableStringRef> folded(
        CFStringCreateMutableCopy(kCFAllocatorDefault, 0, original.get())
    );
    CFStringNormalize(folded.get(), kCFStringNormalizationFormD);
    CFStringFold(folded.get(), kCFCompareCaseInsensitive, nullptr);
    return juce::String::fromCFString(folded.get());
#endif
}

/// Claims a new directory entry atomically, never replacing an occupant or dangling symlink.
bool linkWithoutReplacing(const juce::File& source, const juce::File& destination)
{
    std::error_code error;
    std::filesystem::create_hard_link(nativePath(source), nativePath(destination), error);
    return !error;
}

#if JUCE_WINDOWS
/// Opens a file with the right to delete it.
/// No other program can open the file without sharing it for deletion while the handle is open.
/// Returns null for a read-only file and for one that another program has open without sharing it for deletion.
/// Windows refuses to delete either, through every hard link of the file.
OwnedHandle openForDeletion(const juce::File& file)
{
    if (!file.hasWriteAccess()) {
        return {};
    }
    auto* const handle = CreateFileW(
        file.getFullPathName().toWideCharPointer(),
        DELETE,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        nullptr,
        OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL,
        nullptr
    );
    return OwnedHandle(handle == INVALID_HANDLE_VALUE ? nullptr : handle);
}
#endif

/// Restores only an owned backup into an empty output entry, retaining it on failure.
void restoreOutputBackup(
    const juce::File& backupFile,
    const std::optional<FileIdentity>& identity,
    const juce::File& outputFile
)
{
    if (!identity || !identity->owns(backupFile)) {
        return;
    }
    if (linkWithoutReplacing(backupFile, outputFile)) {
        if (identity->owns(backupFile)) {
            static_cast<void>(deleteFile(backupFile));
        }
    } else {
        logError(
            "Could not restore {}. The previous output was kept at {}",
            outputFile.getFullPathName().quoted(),
            backupFile.getFullPathName().quoted()
        );
    }
}

/// Retains rendered audio under a recovery hard link after publication or rollback fails,
/// so the temporary file's destructor cannot delete audio needed for recovery.
/// On Windows, ReplaceFile can delete the original and then fail to move the replacement into place.
/// Returns the user-facing error describing where the new audio was kept.
juce::String keepNewAudioAfterLostOriginal(const OutputTemporaryFile& temporaryFile, const juce::File& outputFile)
{
    for (int index = 1; index <= MAXIMUM_BACKUP_INDEX; ++index) {
        const auto suffix = index == 1 ? juce::String() : juce::String(index);
        const auto keptFile = outputFile.getSiblingFile(
            outputFile.getFileNameWithoutExtension() + " (recovered)" + suffix + outputFile.getFileExtension()
        );
        if (linkWithoutReplacing(temporaryFile.getFile(), keptFile)) {
            return format("Could not publish the new audio. The new audio was kept as {}", keptFile.getFullPathName());
        }
    }
    temporaryFile.preserve();
    logError("The rendered audio was retained at {}", temporaryFile.getFile().getFullPathName().quoted());
    return format(
        "Could not publish the new audio. The new audio was kept as {}", temporaryFile.getFile().getFullPathName()
    );
}

/// Reports a stale source consistently at every metadata and destruction boundary.
std::unexpected<juce::String> sourceChangedFailure()
{
    return std::unexpected(
        juce::String("The source file changed while audio was being rendered. The original file was left unchanged.")
    );
}

/// Reports a source that cannot be replaced by its rewritten audio, while it still holds its path.
std::unexpected<juce::String> sourceNotReplacedFailure()
{
    return std::unexpected(
        juce::String("Could not replace the original file with the new audio. The original file was left unchanged.")
    );
}

/// Reports an existing output that could not make room for the new one.
std::unexpected<juce::String> outputNotMovedFailure()
{
    return std::unexpected(juce::String("Could not move the existing output file aside"));
}

/// Retains the approved destination in an exclusively claimed backup before vacating its path.
/// A failure leaves no backup behind, because the output is still in place.
std::expected<OutputBackup, juce::String> claimOutputBackup(const juce::File& outputFile, const OutputCommitHook& hook)
{
    const FileIdentity identity(outputFile);
#if JUCE_WINDOWS
    // Held until the output is removed, because a backup of an output that cannot be removed cannot be removed either.
    const auto deletionHandle = openForDeletion(outputFile);
    if (deletionHandle == nullptr) {
        return outputNotMovedFailure();
    }
#endif
    for (int index = 0; index <= MAXIMUM_BACKUP_INDEX; ++index) {
        const auto suffix = index == 0 ? juce::String() : "." + juce::String(index);
        const auto candidate = outputFile.getSiblingFile("." + outputFile.getFileName() + ".backup" + suffix);
        if (hook) {
            hook("before_backup_claim");
        }
        if (!linkWithoutReplacing(outputFile, candidate)) {
            continue;
        }
        if (!identity.owns(outputFile) || !identity.owns(candidate)) {
            // The link holds the file that another program put at the output path, or the one that it replaced.
            if (identity.owns(candidate) || FileIdentity(outputFile).owns(candidate)) {
                static_cast<void>(deleteFile(candidate));
            }
            return sourceChangedFailure();
        }
        if (!deleteFile(outputFile)) {
            static_cast<void>(deleteFile(candidate));
            return outputNotMovedFailure();
        }
        return OutputBackup {.file = candidate, .identity = identity};
    }
    return outputNotMovedFailure();
}

/// Restores the previous output after the rendered audio could not be moved into place, and reports the failure.
/// Keeps the rendered audio when it still exists, unless an unchanged source is still in place.
std::unexpected<juce::String> unpublishedOutputFailure(
    const OutputTemporaryFile& temporaryFile,
    const juce::File& sourceFile,
    const juce::File& outputFile,
    const FileIdentity& expectedSource,
    const OutputBackup& backup
)
{
    // The original still holds its path, so the rendered audio is discarded with its temporary file
    // and nothing is left beside the original.
    if (outputFile == sourceFile && expectedSource.matches(sourceFile)) {
        return sourceNotReplacedFailure();
    }
    restoreOutputBackup(backup.file, backup.identity, outputFile);
    if (temporaryFile.getFile().existsAsFile()) {
        return std::unexpected(keepNewAudioAfterLostOriginal(temporaryFile, outputFile));
    }
    return std::unexpected(juce::String("Could not move the new audio file into place"));
}

/// Reverts only the transaction's published entry and preserves audio when another owner blocks restoration.
std::unexpected<juce::String> rollbackPublishedOutput(
    const OutputTemporaryFile& temporaryFile,
    const juce::File& outputFile,
    const FileIdentity& renderedIdentity,
    const OutputBackup& backup,
    const bool sourceMatches,
    const OutputCommitHook& hook
)
{
    if (hook) {
        hook("before_rollback");
    }
    if (renderedIdentity.owns(outputFile)) {
        static_cast<void>(deleteFile(outputFile));
    }
    restoreOutputBackup(backup.file, backup.identity, outputFile);
    const bool backupNotRestored = backup.identity && !backup.identity->owns(outputFile);
    const bool unownedOccupant = !backup.identity && outputFile.exists() && !renderedIdentity.owns(outputFile);
    if (backupNotRestored || unownedOccupant) {
        return std::unexpected(keepNewAudioAfterLostOriginal(temporaryFile, outputFile));
    }
    if (!sourceMatches) {
        return sourceChangedFailure();
    }
    if (renderedIdentity.owns(temporaryFile.getFile())) {
        static_cast<void>(deleteFile(temporaryFile.getFile()));
    }
    return std::unexpected(juce::String("Could not move the original audio file to the system trash"));
}

/// Shows the files of one folder selected in the platform file manager.
/// Files that no longer exist are left out, and when none exists the folder opens instead.
void revealFolderFiles(const juce::File& folder, const juce::Array<juce::File>& files)
{
    juce::Array<juce::File> existing;
    for (const auto& file : files) {
        if (file.exists()) {
            existing.add(file);
        }
    }
    if (existing.isEmpty()) {
        if (folder.isDirectory()) {
            folder.revealToUser();
        }
        return;
    }
#if JUCE_MAC
    // Finder selects every file of the folder in one window through `open -R`.
    // The process is reaped on a background thread, so it does not linger as a zombie.
    juce::StringArray arguments {"/usr/bin/open", "-R"};
    for (const auto& file : existing) {
        arguments.add(file.getFullPathName());
    }
    if (const auto process = std::make_shared<juce::ChildProcess>(); process->start(arguments, 0)) {
        juce::Thread::launch([process] { process->waitForProcessToFinish(REVEAL_PROCESS_TIMEOUT_MS); });
        return;
    }
#endif
    // Explorer selects only one file per window.
    existing.getFirst().revealToUser();
}

/// Returns the text with the replacement in place of every surrogate, which JUCE only keeps when it is unpaired.
juce::String replaceSurrogates(const juce::String& text, const juce::String& replacement)
{
    constexpr juce::juce_wchar firstSurrogate {0xd800};
    constexpr juce::juce_wchar lastSurrogate {0xdfff};

    juce::String result;
    for (const auto character : text) {
        const bool isSurrogate = character >= firstSurrogate && character <= lastSurrogate;
        result += isSurrogate ? replacement : juce::String::charToString(character);
    }
    return result;
}
}  // namespace

/// Captures the absolute path and current file stats.
FileIdentity::FileIdentity(const juce::File& file) :
    path(file.getFullPathName()),
    fileSize(file.getSize()),
    modifiedTimeMs(file.getLastModificationTime().toMilliseconds())
{
#if JUCE_WINDOWS
    auto* const handle = CreateFileW(
        file.getFullPathName().toWideCharPointer(),
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        nullptr,
        OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL,
        nullptr
    );
    if (handle != INVALID_HANDLE_VALUE) {
        BY_HANDLE_FILE_INFORMATION information {};
        if (GetFileInformationByHandle(handle, &information) != 0) {
            platformId = std::pair {
                static_cast<std::uint64_t>(information.dwVolumeSerialNumber),
                (static_cast<std::uint64_t>(information.nFileIndexHigh) << 32U) | information.nFileIndexLow
            };
            preciseTimes.first = static_cast<std::int64_t>(
                (static_cast<std::uint64_t>(information.ftLastWriteTime.dwHighDateTime) << 32U)
                | information.ftLastWriteTime.dwLowDateTime
            );
        }
        CloseHandle(handle);
    }
#else
    struct stat information {};
    if (::stat(file.getFullPathName().toRawUTF8(), &information) == 0 && S_ISREG(information.st_mode)) {
        platformId = std::pair {
            static_cast<std::uint64_t>(information.st_dev), static_cast<std::uint64_t>(information.st_ino)
        };
#if JUCE_MAC
        preciseTimes
            = {information.st_mtimespec.tv_sec * NANOSECONDS_PER_SECOND + information.st_mtimespec.tv_nsec,
               information.st_ctimespec.tv_sec * NANOSECONDS_PER_SECOND + information.st_ctimespec.tv_nsec};
#else
        preciseTimes
            = {information.st_mtim.tv_sec * NANOSECONDS_PER_SECOND + information.st_mtim.tv_nsec,
               information.st_ctim.tv_sec * NANOSECONDS_PER_SECOND + information.st_ctim.tv_nsec};
#endif
    }
#endif
}

/// Returns true while the path still holds the captured version of the file, whatever its status time is.
bool FileIdentity::describes(const juce::File& file) const
{
    return isSameVersion(FileIdentity(file)) && file.existsAsFile();
}

/// Compares two captured identities without filesystem access, ignoring the status time.
/// A missing native identifier never matches, even when the coarse file metadata agrees.
bool FileIdentity::isSameVersion(const FileIdentity& other) const
{
    return platformId && path == other.path && platformId == other.platformId && fileSize == other.fileSize
        && modifiedTimeMs == other.modifiedTimeMs && preciseTimes.first == other.preciseTimes.first;
}

/// Requires the same existing source and content stats, including native file identity.
/// This is a stale-source guard, not a filesystem compare-and-swap operation.
bool FileIdentity::matches(const juce::File& file) const
{
    const FileIdentity current(file);
    return path == current.path && owns(file) && preciseTimes == current.preciseTimes;
}

/// Recognizes an owned file after a rename or link changed its status time.
bool FileIdentity::owns(const juce::File& file) const
{
    const FileIdentity current(file);
    return platformId && platformId == current.platformId && file.existsAsFile() && fileSize == current.fileSize
        && modifiedTimeMs == current.modifiedTimeMs && preciseTimes.first == current.preciseTimes.first;
}

/// Chooses an unpredictable hidden path whose cleanup can be disabled on a recovery failure.
OutputTemporaryFile::OutputTemporaryFile(const juce::File& output) :
    file(output.getSiblingFile(
        "." + output.getFileNameWithoutExtension() + "_temp" + juce::Uuid().toDashedString() + output.getFileExtension()
    ))
{}

/// Removes only the temporary output when recovery has not retained it.
OutputTemporaryFile::~OutputTemporaryFile()
{
    if (!retained) {
        static_cast<void>(deleteFile(file));
    }
}

/// Returns the rendered file path.
const juce::File& OutputTemporaryFile::getFile() const
{
    return file;
}

/// Keeps the original temporary path as the last recovery fallback.
void OutputTemporaryFile::preserve() const
{
    retained = true;
}

/// Resolves only the existing destination parent, so absent outputs and directory aliases share a key.
juce::String resolvedOutputKey(const juce::File& file)
{
    std::error_code error;
    auto parent = std::filesystem::weakly_canonical(nativePath(file.getParentDirectory()), error);
    if (error) {
        parent = nativePath(file.getParentDirectory());
    }
    return fileNameKey(parent / nativePath(file).filename());
}

/// Moves a file or folder to the OS trash or recycle bin.
/// A missing file is reported separately from a moved one,
/// so a caller that needs the file to end up in the trash can tell the two apart.
/// On Windows, a file on a drive without a recycle bin, such as a network share, is left in place and fails,
/// because the shell would otherwise delete it permanently.
TrashResult moveToTrash(const juce::File& file)
{
    if (!file.exists()) {
        return TrashResult::alreadyMissing;
    }

#if JUCE_WINDOWS
    const bool moved = moveToRecycleBin(file);
#else
    const bool moved = file.moveToTrash();
#endif

    return moved ? TrashResult::moved : TrashResult::failed;
}

/// FileDisposer that moves the file to the system trash.
/// Returns true when the file is gone afterwards, including when it did not exist.
bool trashFile(const juce::File& file)
{
    return moveToTrash(file) != TrashResult::failed;
}

/// Returns the platform-appropriate label for the menu item that reveals a file in the file manager.
juce::String revealInFileManagerLabel()
{
#if JUCE_MAC
    return "Reveal in Finder";
#elif JUCE_WINDOWS
    return "Reveal in Explorer";
#else
    return "Reveal in File Manager";
#endif
}

/// Groups files by their parent folder, keeping the order in which folders and files first appear.
/// Duplicate files are listed once.
/// Folders beyond maximumFolders are counted in skippedFolders instead of returned.
FolderGroups groupByParentFolder(const juce::Array<juce::File>& files, const int maximumFolders)
{
    FolderGroups result;
    juce::Array<juce::File> skipped;
    juce::Array<juce::File> seenFiles;
    for (const auto& file : files) {
        if (file == juce::File() || seenFiles.contains(file)) {
            continue;
        }
        seenFiles.add(file);
        const auto folder = file.getParentDirectory();
        const auto group
            = std::ranges::find_if(result.groups, [&folder](const auto& entry) { return entry.first == folder; });
        if (group != result.groups.end()) {
            group->second.add(file);
        } else if (std::cmp_less(result.groups.size(), maximumFolders)) {
            result.groups.emplace_back(folder, juce::Array<juce::File> {file});
        } else {
            skipped.addIfNotAlreadyThere(folder);
        }
    }
    result.skippedFolders = skipped.size();
    return result;
}

/// Reveals the files in the platform file manager, one window per parent folder, up to maximumRevealFolders.
/// Finder selects every file of a folder in its window, Explorer only the first of them.
/// Returns the number of folders left out because of the limit.
int revealFilesInFileManager(const juce::Array<juce::File>& files)
{
    const auto folders = groupByParentFolder(files, MAXIMUM_REVEAL_FOLDERS);
    for (const auto& [folder, folderFiles] : folders.groups) {
        revealFolderFiles(folder, folderFiles);
    }
    return folders.skippedFolders;
}

/// Opens each distinct parent folder of the files in the platform file manager, up to maximumRevealFolders.
/// Returns the number of folders left out because of the limit.
int openParentDirectories(const juce::Array<juce::File>& files)
{
    const auto folders = groupByParentFolder(files, MAXIMUM_REVEAL_FOLDERS);
    for (const auto& [folder, folderFiles] : folders.groups) {
        if (folder.isDirectory()) {
            folder.revealToUser();
        }
    }
    return folders.skippedFolders;
}

/// Deletes a file and logs an error if the deletion fails.
/// Returns true if the file did not exist or was deleted successfully.
bool deleteFile(const juce::File& file)
{
    if (!file.exists()) {
        return true;
    }

    if (!file.deleteFile()) {
        logError("Failed to delete file: {}", file.getFullPathName().quoted());
        return false;
    }

    return true;
}

/// Returns the extension text trimmed, lowercased, and without the leading dot, for example "mp3".
juce::String normalizeExtension(const juce::String& extension)
{
    auto value = extension.trim().toLowerCase();

    if (value.startsWithChar('.')) {
        value = value.substring(1);
    }

    return value;
}

/// Returns the file's extension lowercased and without the leading dot, for example "mp3".
juce::String fileExtension(const juce::File& file)
{
    return normalizeExtension(file.getFileExtension());
}

/// Returns true when the whole path is valid Unicode, so its text form is valid UTF-8.
/// Windows allows half of a surrogate pair in a name, which no text encoding can represent,
/// and JUCE keeps it as bytes that other programs and the shared cache cannot read as text.
bool hasValidName(const juce::File& file)
{
    const auto& path = file.getFullPathName();
    return juce::CharPointer_UTF8::isValidString(path.toRawUTF8(), static_cast<int>(path.getNumBytesAsUTF8()));
}

/// Returns the full path as valid UTF-8 for messages, with U+FFFD in place of each unpaired surrogate.
/// The result of a path that is not valid Unicode does not name the file.
juce::String printablePath(const juce::File& file)
{
    constexpr juce::juce_wchar replacementCharacter {0xfffd};
    return replaceSurrogates(file.getFullPathName(), juce::String::charToString(replacementCharacter));
}

/// Returns the text without the unpaired surrogates that valid UTF-8 cannot hold, for the names of written files.
juce::String withoutInvalidCharacters(const juce::String& text)
{
    return replaceSurrogates(text, {});
}

/// Returns true for a file that analysis skips as hidden: one with the hidden attribute or a name starting with a dot.
/// Dot-prefixed files count on every platform, because juce::File::isHidden only checks the attribute on Windows.
/// This includes AppleDouble "._" files, which hold macOS metadata on non-Apple file systems and are never audio.
bool isHiddenFile(const juce::File& file)
{
    return file.isHidden() || file.getFileName().startsWithChar('.');
}

/// Returns true when the file or a folder between it and the root has a name starting with a dot.
/// The directory iterator of JUCE leaves such folders out only on macOS, where the system hides them.
/// The name of the root itself does not count, because the user chose it.
bool isHiddenBelow(const juce::File& root, const juce::File& file)
{
    const auto separator = juce::File::getSeparatorString();
    // Only the path of a drive root ends with a separator, so one is added in front of the rest.
    const auto relativePath = separator + file.getFullPathName().substring(root.getFullPathName().length());
    return relativePath.contains(separator + ".");
}

/// Returns true when the file system confirms that no file has this path.
/// A path that cannot be checked, such as one without access or a link that leads to itself, is not confirmed.
/// On Windows, the prefixed form of the path also reaches a long path where the system has long paths turned off,
/// which otherwise looks like a missing file.
bool isConfirmedMissing(const juce::File& file)
{
#if JUCE_WINDOWS
    const auto& fullPath = file.getFullPathName();
    const juce::String prefix {R"(\\?\)"};
    const std::filesystem::path path {
        (fullPath.startsWith(R"(\\)") ? prefix + "UNC" + fullPath.substring(1) : prefix + fullPath).toWideCharPointer()
    };
#else
    const auto path = nativePath(file);
#endif
    std::error_code error;
    const auto type = std::filesystem::status(path, error).type();
    const auto isUnchecked = type == std::filesystem::file_type::none || type == std::filesystem::file_type::unknown;
    return !isUnchecked && type != std::filesystem::file_type::regular;
}

/// Returns true for an existing file, or a symbolic link to one.
/// On Windows, juce::File::existsAsFile is also true for a link whose target is missing.
bool isRegularFile(const juce::File& file)
{
    std::error_code error;
    return std::filesystem::is_regular_file(nativePath(file), error);
}

/// Returns true for an MP3 file.
bool isMp3File(const juce::File& file)
{
    return fileExtension(file) == "mp3";
}

/// Returns true for an AIFF family file: .aif, .aiff, or .aifc.
bool isAiffFile(const juce::File& file)
{
    const auto extension = fileExtension(file);
    return extension == "aif" || extension == "aiff" || extension == "aifc";
}

/// Returns true for a WAV file: .wav or .wave.
bool isWavFile(const juce::File& file)
{
    const auto extension = fileExtension(file);
    return extension == "wav" || extension == "wave";
}

/// Returns the user-facing error for an output path that is already taken by a file other than the source.
juce::String existingOutputMessage(const juce::File& outputFile)
{
    return format("Output file {} already exists. Use force overwrite to replace it.", outputFile.getFileName());
}

/// Disposes of a copy of the file under the same name, leaving the file itself in place.
/// Used before an in-place rewrite that cannot be repeated to get back to the original,
/// so the original stays recoverable from the trash.
/// The copy is made in a new folder in the system temp directory, which is removed afterwards.
/// Each call gets its own uniquely named folder, because workers back up files concurrently,
/// and a shared folder name would let one worker delete the copy of another before it reached the trash.
/// It owns its File value so concurrent calls do not share mutable path-encoding storage during native file operations.
/// Returns true when the copy was made and disposed of.
bool disposeOfCopy(const juce::File file, const FileDisposer& disposeFile)
{
    const auto parentDirectory = juce::File::getSpecialLocation(juce::File::tempDirectory).getChildFile("AudioBatch");
    if (!parentDirectory.createDirectory() && !parentDirectory.isDirectory()) {
        logError("Could not create the backup parent folder {}", parentDirectory.getFullPathName().quoted());
        return false;
    }
    const auto directory = parentDirectory.getChildFile(format("original-{}", juce::Uuid().toDashedString()));

    if (directory.exists() || !directory.createDirectory()) {
        logError("Could not claim the backup folder {}", directory.getFullPathName().quoted());
        return false;
    }

    const auto copy = directory.getChildFile(file.getFileName());
    // The disposer reports a missing file as gone, so the copy is checked first,
    // otherwise a lost copy would count as a recoverable original.
    const auto copied = file.copyFileTo(copy);
#if JUCE_WINDOWS
    if (!copied) {
        const std::error_code error(static_cast<int>(GetLastError()), std::system_category());
        logError(
            "Could not copy {} to {} before disposal: {}",
            file.getFullPathName().quoted(),
            copy.getFullPathName().quoted(),
            error.message()
        );
    }
#else
    if (!copied) {
        logError(
            "Could not copy {} to {} before disposal", file.getFullPathName().quoted(), copy.getFullPathName().quoted()
        );
    }
#endif
    const bool disposed = copied && copy.existsAsFile() && disposeFile(copy);

    if (!directory.deleteRecursively()) {
        logWarn("Could not remove the temporary folder {}", directory.getFullPathName().quoted());
    }

    return disposed;
}

/// Checks that the folder of a converted output can publish it, before any audio is rendered.
/// A converted output is published with a hard link, which some volumes do not have,
/// such as FAT and exFAT drives and some network shares.
/// A hidden probe file is linked to a second name in the folder, and both are removed,
/// so such a source fails at once and leaves no file behind.
/// A source rewritten in place is replaced without a link and needs no probe.
/// The link function defaults to a real hard link.
/// Returns the user-facing error when the folder cannot hold the probe or its link.
std::expected<void, juce::String> checkHardLinkSupport(
    const juce::File& sourceFile,
    const juce::File& outputFile,
    const HardLinker& link
)
{
    if (outputFile == sourceFile) {
        return {};
    }
    const auto probe
        = outputFile.getSiblingFile(utils::format("{}{}", HARD_LINK_PROBE_PREFIX, juce::Uuid().toDashedString()));
    // The name of the probe starts with its only dot, so replacing its extension would leave every link the same name.
    const auto linked = probe.getSiblingFile(probe.getFileName() + ".link");
    if (!probe.create()) {
        return std::unexpected(juce::String("Could not create temporary output file"));
    }
    const bool supported = link ? link(probe, linked) : linkWithoutReplacing(probe, linked);
    if (supported && !deleteFile(linked)) {
        logWarn("Could not remove the hard link probe {}", linked.getFullPathName().quoted());
    }
    if (!deleteFile(probe)) {
        logWarn("Could not remove the hard link probe {}", probe.getFullPathName().quoted());
    }
    if (!supported) {
        return std::unexpected(
            juce::String(
                "The output folder does not support hard links, which converting a file requires. "
                "The original file was left unchanged."
            )
        );
    }
    return {};
}

/// Checks that a source can be replaced by its rewritten audio, before a copy of it is disposed of.
/// Windows refuses to replace a read-only file and one that another program has open without sharing it for deletion,
/// so the copy of an original that stays in place would be disposed of for nothing.
/// Other platforms replace such files, and the check passes there.
/// Returns the user-facing error when the file cannot be replaced.
std::expected<void, juce::String> checkSourceReplaceable([[maybe_unused]] const juce::File& sourceFile)
{
#if JUCE_WINDOWS
    if (!openForDeletion(sourceFile)) {
        return sourceNotReplacedFailure();
    }
#endif
    return {};
}

/// Checks that the output path can take the output of the given source,
/// and returns the user-facing error when it cannot.
/// A folder at the output path is never replaced, even with overwriteExisting,
/// and a different file there needs overwriteExisting.
/// The services check this before rendering, so a doomed file fails before any work is done.
std::expected<void, juce::String> checkOutputPath(
    const juce::File& sourceFile,
    const juce::File& outputFile,
    const bool overwriteExisting
)
{
    if (outputFile == sourceFile || !outputFile.exists()) {
        return {};
    }

    if (!outputFile.existsAsFile()) {
        return std::unexpected(
            format("Output path {} is not a file and cannot be replaced.", outputFile.getFileName())
        );
    }

    if (!overwriteExisting) {
        return std::unexpected(existingOutputMessage(outputFile));
    }

    return {};
}

/// Publishes audio without replacing a concurrent destination and rolls back only owned directory entries.
/// Native identity checks narrow stale-source races, but cannot make path based disposal an atomic compare-and-swap.
std::expected<void, juce::String> commitTemporaryOutput(
    const OutputTemporaryFile& temporaryFile,
    const juce::File& sourceFile,
    const juce::File& outputFile,
    const bool overwriteExisting,
    const FileIdentity& expectedSource,
    const FileDisposer& disposeFile,
    const OutputCommitHook& hook
)
{
    const auto notify = [&hook](const juce::String& stage) {
        if (hook) {
            hook(stage);
        }
    };
    if (!expectedSource.matches(sourceFile)) {
        return sourceChangedFailure();
    }
    if (auto check = checkOutputPath(sourceFile, outputFile, overwriteExisting); !check) {
        return check;
    }
    const bool replacingSource = outputFile == sourceFile;
    OutputBackup backup;
    if (!replacingSource && outputFile.exists()) {
        auto claimed = claimOutputBackup(outputFile, hook);
        if (!claimed) {
            return std::unexpected(claimed.error());
        }
        backup = std::move(*claimed);
    }
    notify("before_publish");
    if (!expectedSource.matches(sourceFile)) {
        restoreOutputBackup(backup.file, backup.identity, outputFile);
        if (backup.identity && !backup.identity->owns(outputFile)) {
            return std::unexpected(keepNewAudioAfterLostOriginal(temporaryFile, outputFile));
        }
        return sourceChangedFailure();
    }
    const FileIdentity renderedIdentity(temporaryFile.getFile());
    const bool published = replacingSource ? temporaryFile.getFile().replaceFileIn(outputFile)
                                           : linkWithoutReplacing(temporaryFile.getFile(), outputFile);
    if (!published) {
        return unpublishedOutputFailure(temporaryFile, sourceFile, outputFile, expectedSource, backup);
    }
    if (!replacingSource) {
        notify("before_dispose");
        const bool sourceMatches = expectedSource.matches(sourceFile);
        if (!sourceMatches || !renderedIdentity.owns(outputFile) || !disposeFile(sourceFile)) {
            return rollbackPublishedOutput(temporaryFile, outputFile, renderedIdentity, backup, sourceMatches, hook);
        }
    }
    if (!replacingSource && !renderedIdentity.owns(outputFile)) {
        return std::unexpected(keepNewAudioAfterLostOriginal(temporaryFile, outputFile));
    }
    if (backup.identity && backup.identity->owns(backup.file) && !disposeFile(backup.file)) {
        logWarn("Could not dispose of the previous output, it was kept as {}", backup.file.getFullPathName().quoted());
    }
    if (renderedIdentity.owns(temporaryFile.getFile())) {
        static_cast<void>(deleteFile(temporaryFile.getFile()));
    }
    return {};
}

/// Chooses a browse location, preferring the existing Dropbox directory, then Music, then the home directory.
juce::File getDefaultBrowseDirectory()
{
    auto homeDirectory = juce::File::getSpecialLocation(juce::File::userHomeDirectory);
#if JUCE_WINDOWS
    juce::File dropboxDirectory("D:\\Dropbox");
#else
    auto dropboxDirectory = homeDirectory.getChildFile("Dropbox");
#endif
    if (dropboxDirectory.isDirectory()) {
        return dropboxDirectory;
    }
    if (auto musicDirectory = juce::File::getSpecialLocation(juce::File::userMusicDirectory);
        musicDirectory.isDirectory())
    {
        return musicDirectory;
    }
    return homeDirectory;
}
}  // namespace audiobatch::utils
