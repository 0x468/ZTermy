#pragma once

#include <QString>
#include <QStringView>

#include <cstdint>
#include <expected>
#include <stop_token>

namespace ztermy::platform
{
enum class WindowsArchiveFormat : std::uint8_t
{
    TarGzip,
    Zip
};
enum class WindowsArchiveError : std::uint8_t
{
    Cancelled,
    Unavailable,
    ConversionFailed
};

// The caller owns a private staging directory and writes a trusted TAR to
// source.tar first. Only the format selects an output filename or switches.
[[nodiscard]] std::expected<QString, WindowsArchiveError>
convertStagedTar(const QString &workingDirectory, WindowsArchiveFormat format, const std::stop_token &token);

enum class WindowsArchivePublishError : std::uint8_t
{
    DestinationExists,
    LocalIo
};
[[nodiscard]] bool validWindowsArchiveComponent(QStringView name);
[[nodiscard]] std::expected<void, WindowsArchivePublishError>
publishWindowsArchiveDirectory(const QString &staging, const QString &destination);
} // namespace ztermy::platform
