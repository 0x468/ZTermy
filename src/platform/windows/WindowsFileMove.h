#pragma once

#include <QString>

#include <cstdint>

namespace ztermy::platform
{
enum class FileRenameResult : std::uint8_t
{
    Moved,
    DifferentVolume,
    Failed,
};

// Do not replace an existing file, or use Win32's copy-and-delete fallback.
[[nodiscard]] FileRenameResult renameWindowsFileNoReplace(const QString &from, const QString &to);
} // namespace ztermy::platform
