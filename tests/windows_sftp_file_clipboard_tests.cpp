#include "platform/windows/WindowsFileClipboard.h"

#include <QScopeGuard>
#include <QTest>

#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>

#include <cstring>
#include <initializer_list>
#include <string>
#include <string_view>

class SftpClipboardProbe final : public QObject
{
    Q_OBJECT

private slots:
    void nativeDropPathsAndLimits();
    void ignoresTextAndWindowsDevicePaths();
};

namespace
{
HGLOBAL makeDrop(std::initializer_list<std::wstring_view> paths)
{
    std::wstring raw;
    for (const auto path : paths)
    {
        raw.append(path);
        raw.push_back(L'\0');
    }
    raw.push_back(L'\0');
    const auto bytes = raw.size() * sizeof(wchar_t);
    const HGLOBAL drop = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, sizeof(DROPFILES) + bytes);
    auto *base = static_cast<DROPFILES *>(GlobalLock(drop));
    if (!base)
    {
        GlobalFree(drop);
        return nullptr;
    }
    *base = DROPFILES{.pFiles = sizeof(DROPFILES), .fWide = TRUE};
    std::memcpy(base + 1, raw.data(), bytes);
    GlobalUnlock(drop);
    return drop;
}
} // namespace

void SftpClipboardProbe::nativeDropPathsAndLimits()
{
    using namespace ztermy::platform;
    const auto drop = makeDrop({LR"(C:\测试\folder #1)", LR"(\\server\share\2026.txt)", LR"(\\?\C:\long\条目.txt)",
                                LR"(\\?\UNC\server\share\foo)"});
    QVERIFY(drop);
    const auto free = qScopeGuard([drop] {
        GlobalFree(drop);
    });
    const auto files = decodeWindowsFileDrop(drop, 4);
    QVERIFY(files);
    QCOMPARE(*files, QStringList({QStringLiteral("C:/测试/folder #1"), QStringLiteral("//server/share/2026.txt"),
                                  QStringLiteral("C:/long/条目.txt"), QStringLiteral("//server/share/foo")}));
    const auto limited = decodeWindowsFileDrop(drop, 3);
    QVERIFY(!limited);
    QCOMPARE(limited.error(), FileClipboardError::TooManyFiles);
}

void SftpClipboardProbe::ignoresTextAndWindowsDevicePaths()
{
    using namespace ztermy::platform;
    const auto missing = decodeWindowsFileDrop(nullptr, 4);
    QVERIFY(missing && missing->empty());
    for (const auto path : {LR"(relative\evil.txt)", LR"(\\.\PhysicalDrive0)", LR"(\\?\GLOBALROOT\Device\disk)"})
    {
        const auto drop = makeDrop({path});
        QVERIFY(drop);
        const auto free = qScopeGuard([drop] {
            GlobalFree(drop);
        });
        const auto result = decodeWindowsFileDrop(drop, 4);
        QVERIFY(!result);
        QCOMPARE(result.error(), FileClipboardError::InvalidFileList);
    }
}

QTEST_GUILESS_MAIN(SftpClipboardProbe)

#include "windows_sftp_file_clipboard_tests.moc"
