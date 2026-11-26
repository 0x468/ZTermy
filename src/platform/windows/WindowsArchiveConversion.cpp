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
} // namespace ztermy::platform
