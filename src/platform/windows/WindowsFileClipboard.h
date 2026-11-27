#pragma once

#include <QStringList>

#include <cstdint>
#include <expected>

namespace ztermy::platform
{
enum class FileClipboardError : std::uint8_t
{
    Unavailable,
    TooManyFiles,
    InvalidFileList,
};

using FileClipboardResult = std::expected<QStringList, FileClipboardError>;

// Interprets a native HDROP, which remains owned by the caller.
[[nodiscard]] FileClipboardResult decodeWindowsFileDrop(void *drop, unsigned maximumFiles);
[[nodiscard]] FileClipboardResult readWindowsClipboardFiles(unsigned maximumFiles);
[[nodiscard]] std::uint32_t windowsClipboardSequence() noexcept;
} // namespace ztermy::platform
