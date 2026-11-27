#include "WindowsFileClipboard.h"

#include <QDir>
#include <QScopeGuard>

#include <windows.h>
#include <shellapi.h>

#include <limits>
#include <string>

namespace ztermy::platform
{
std::uint32_t windowsClipboardSequence() noexcept
{
    return GetClipboardSequenceNumber();
}

FileClipboardResult decodeWindowsFileDrop(void *const handle, const unsigned maximumFiles)
{
    const auto drop = static_cast<HDROP>(handle);
    if (!drop)
    {
        return QStringList{};
    }
    const UINT count = DragQueryFileW(drop, std::numeric_limits<UINT>::max(), nullptr, 0);
    if (count > maximumFiles)
    {
        return std::unexpected(FileClipboardError::TooManyFiles);
    }
    QStringList paths;
    paths.reserve(count);
    for (UINT index = 0; index < count; ++index)
    {
        const UINT length = DragQueryFileW(drop, index, nullptr, 0);
        if (length == 0 || length >= 32767)
        {
            return std::unexpected(FileClipboardError::InvalidFileList);
        }
        std::wstring buffer(length + 1, L'\0');
        if (DragQueryFileW(drop, index, buffer.data(), length + 1) != length)
        {
            return std::unexpected(FileClipboardError::InvalidFileList);
        }
        QString path = QDir::fromNativeSeparators(QString::fromWCharArray(buffer.data(), length));
        if (path.startsWith(QStringLiteral("//?/UNC/"), Qt::CaseInsensitive))
        {
            path = QStringLiteral("//") + path.mid(8);
        }
        else if (path.startsWith(QStringLiteral("//?/")) && path.size() >= 7 && path[5] == u':' && path[6] == u'/')
        {
            path.remove(0, 4);
        }
        const auto driveLetter = path.isEmpty() ? QChar{} : path[0].toUpper();
        const bool drivePath =
            path.size() >= 3 && driveLetter >= u'A' && driveLetter <= u'Z' && path[1] == u':' && path[2] == u'/';
        const bool networkPath = path.startsWith(QStringLiteral("//")) && !path.startsWith(QStringLiteral("//./"))
                                 && !path.startsWith(QStringLiteral("//?/")) && path.indexOf(u'/', 2) > 2;
        if (!drivePath && !networkPath)
        {
            return std::unexpected(FileClipboardError::InvalidFileList);
        }
        paths.push_back(path);
    }
    return paths;
}

FileClipboardResult readWindowsClipboardFiles(const unsigned maximumFiles)
{
    if (!OpenClipboard(nullptr))
    {
        return std::unexpected(FileClipboardError::Unavailable);
    }
    const auto close = qScopeGuard([] {
        CloseClipboard();
    });
    if (!IsClipboardFormatAvailable(CF_HDROP))
    {
        return QStringList{};
    }
    if (const auto drop = GetClipboardData(CF_HDROP))
    {
        return decodeWindowsFileDrop(drop, maximumFiles);
    }
    return std::unexpected(FileClipboardError::Unavailable);
}
} // namespace ztermy::platform
