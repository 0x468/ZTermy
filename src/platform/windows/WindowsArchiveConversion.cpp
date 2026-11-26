#include "WindowsArchiveConversion.h"

#include <QDir>
#include <QFileInfo>
#include <QProcess>

#include <windows.h>

#include <array>

namespace ztermy::platform
{
std::expected<QString, WindowsArchiveError>
convertStagedTar(const QString &workingDirectory, const WindowsArchiveFormat format, const std::stop_token &token)
{
    using Error = WindowsArchiveError;
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    std::array<wchar_t, MAX_PATH + 1> path{};
    const auto count = GetSystemDirectoryW(path.data(), static_cast<UINT>(path.size()));
    if (count == 0 || count >= path.size())
        return std::unexpected(Error::Unavailable);
    const auto systemDirectory = QString::fromWCharArray(path.data(), static_cast<qsizetype>(count));
    const auto executable = QDir(systemDirectory).filePath(QStringLiteral("tar.exe"));
    if (!QFileInfo(executable).isFile())
        return std::unexpected(Error::Unavailable);
    const QDir staging(workingDirectory);
    if (!QFileInfo(staging.filePath(QStringLiteral("source.tar"))).isFile())
        return std::unexpected(Error::ConversionFailed);

    const auto output =
        format == WindowsArchiveFormat::Zip ? QStringLiteral("result.zip") : QStringLiteral("result.tar.gz");
    auto absoluteOutput = staging.absoluteFilePath(output);
    if (QFileInfo::exists(absoluteOutput))
        return std::unexpected(Error::ConversionFailed);
    QProcess process;
    process.setWorkingDirectory(staging.absolutePath());
    process.setProgram(executable);
    process.setArguments(format == WindowsArchiveFormat::Zip
                             ? QStringList{QStringLiteral("--options"), QStringLiteral("zip:hdrcharset=UTF-8"),
                                           QStringLiteral("-caf"), output, QStringLiteral("@source.tar")}
                             : QStringList{QStringLiteral("--format=pax"), QStringLiteral("-czf"), output,
                                           QStringLiteral("@source.tar")});
    const auto nullDevice = QProcess::nullDevice();
    process.setStandardInputFile(nullDevice);
    process.setStandardOutputFile(nullDevice);
    process.setStandardErrorFile(nullDevice);
    process.setCreateProcessArgumentsModifier([](QProcess::CreateProcessArguments *args) {
        args->flags |= CREATE_NO_WINDOW;
    });
    process.start();
    if (!process.waitForStarted(5'000))
        return std::unexpected(Error::ConversionFailed);
    while (process.state() != QProcess::NotRunning)
    {
        if (token.stop_requested())
        {
            process.kill();
            process.waitForFinished(3'000);
            return std::unexpected(Error::Cancelled);
        }
        process.waitForFinished(100);
    }
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    if (process.exitStatus() != QProcess::NormalExit || process.exitCode() != 0
        || QFileInfo(absoluteOutput).size() <= 0)
        return std::unexpected(Error::ConversionFailed);
    return absoluteOutput;
}

bool validWindowsArchiveComponent(const QStringView name)
{
    if (name.isEmpty() || name == u"." || name == u".." || name.size() > 255 || name.back() == u' '
        || name.back() == u'.')
        return false;
    for (const QChar c : name)
        if (c.unicode() < 32 || QStringView(u"<>:\"/\\|?*").contains(c))
            return false;
    const auto dot = name.indexOf(u'.');
    const auto base = name.left(dot == -1 ? name.size() : dot).trimmed().toString().toUpper();
    if (base == QStringLiteral("CON") || base == QStringLiteral("PRN") || base == QStringLiteral("AUX")
        || base == QStringLiteral("NUL") || base == QStringLiteral("CONIN$") || base == QStringLiteral("CONOUT$"))
        return false;
    return !(base.size() == 4 && (base.startsWith(QStringLiteral("COM")) || base.startsWith(QStringLiteral("LPT")))
             && QStringView(u"123456789\u00b9\u00b2\u00b3").contains(base.back()));
}

std::expected<void, WindowsArchivePublishError> publishWindowsArchiveDirectory(const QString &staging,
                                                                               const QString &destination)
{
    const auto from = QDir::toNativeSeparators(staging);
    const auto to = QDir::toNativeSeparators(destination);
    if (MoveFileExW(reinterpret_cast<LPCWSTR>(from.utf16()), reinterpret_cast<LPCWSTR>(to.utf16()),
                    MOVEFILE_WRITE_THROUGH)
        != 0)
        return {};
    const auto error = GetLastError();
    const QFileInfo target(destination);
    return std::unexpected(error == ERROR_ALREADY_EXISTS || error == ERROR_FILE_EXISTS || target.exists()
                                   || target.isSymLink()
                               ? WindowsArchivePublishError::DestinationExists
                               : WindowsArchivePublishError::LocalIo);
}
} // namespace ztermy::platform
