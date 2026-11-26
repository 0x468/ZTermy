#include "platform/windows/WindowsExternalDocument.h"

#include <QDir>
#include <QFileInfo>
#include <QScopeGuard>

#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shlwapi.h>

namespace ztermy::platform
{
namespace
{
bool isDocument(const QString &localPath)
{
    const QFileInfo file(localPath);
    const auto extension = (QLatin1Char('.') + file.suffix()).toStdWString();
    const auto path = QDir::toNativeSeparators(localPath).toStdWString();
    DWORD executableType = 0;
    return file.isFile() && !file.isSymbolicLink() && !AssocIsDangerous(extension.c_str())
           && !GetBinaryTypeW(path.c_str(), &executableType);
}
} // namespace

bool prepareExternalDocument(const QString &localPath)
{
    if (!isDocument(localPath) || FAILED(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)))
        return false;
    const auto uninitialize = qScopeGuard([] {
        CoUninitialize();
    });
    IAttachmentExecute *attachment = nullptr;
    if (FAILED(CoCreateInstance(CLSID_AttachmentServices, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&attachment))))
        return false;
    const auto release = qScopeGuard([&] {
        attachment->Release();
    });
    const auto path = QDir::toNativeSeparators(localPath).toStdWString();
    return SUCCEEDED(attachment->SetLocalPath(path.c_str())) && SUCCEEDED(attachment->CheckPolicy())
           && SUCCEEDED(attachment->Save());
}

bool openExternalDocument(const QString &localPath, const bool chooseApplication)
{
    if (!isDocument(localPath))
        return false;
    const auto path = QDir::toNativeSeparators(localPath).toStdWString();
    const auto parent = GetActiveWindow();
    if (chooseApplication)
    {
        const OPENASINFO options{.pcszFile = path.c_str(), .pcszClass = nullptr, .oaifInFlags = OAIF_EXEC};
        return SHOpenWithDialog(parent, &options) == S_OK;
    }
    SHELLEXECUTEINFOW options{};
    options.cbSize = sizeof(options);
    options.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    options.hwnd = parent;
    options.lpVerb = L"open";
    options.lpFile = path.c_str();
    options.nShow = SW_SHOWNORMAL;
    return ShellExecuteExW(&options) != FALSE;
}
} // namespace ztermy::platform
