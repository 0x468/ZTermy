#include "WindowsFileMove.h"

#include <QDir>

#include <windows.h>

namespace ztermy::platform
{
FileRenameResult renameWindowsFileNoReplace(const QString &from, const QString &to)
{
    const auto nativeFrom = QDir::toNativeSeparators(from);
    const auto nativeTo = QDir::toNativeSeparators(to);
    if (MoveFileExW(reinterpret_cast<LPCWSTR>(nativeFrom.utf16()), reinterpret_cast<LPCWSTR>(nativeTo.utf16()), 0))
        return FileRenameResult::Moved;
    return GetLastError() == ERROR_NOT_SAME_DEVICE ? FileRenameResult::DifferentVolume : FileRenameResult::Failed;
}
} // namespace ztermy::platform
