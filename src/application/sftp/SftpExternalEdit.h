#pragma once

#include "application/sftp/SftpClient.h"

#include <QByteArray>
#include <QString>

namespace ztermy::sftp
{

enum class SftpExternalEditError : std::uint8_t
{
    UnsupportedFile,
    Changed,
    LocalIo,
    RemoteIo,
    Cancelled,
    Blocked,
};

struct SftpExternalSnapshot final
{
    std::string remotePath;
    DirectoryEntry metadata;
    QByteArray digest;
};

[[nodiscard]] std::expected<QByteArray, SftpExternalEditError> fingerprintSftpFile(SftpClient &client,
                                                                                   std::string_view remotePath,
                                                                                   std::uint64_t expectedSize,
                                                                                   const std::stop_token &token);

// Both operations run on an authenticated SFTP worker. The caller owns the
// temporary local directory and its lifetime; no shell or editor is launched here.
[[nodiscard]] std::expected<SftpExternalSnapshot, SftpExternalEditError>
copySftpFileForExternalOpen(SftpClient &client, std::string_view remotePath, const QString &localPath,
                            const std::stop_token &token);

[[nodiscard]] std::expected<SftpExternalSnapshot, SftpExternalEditError>
saveSftpExternalFile(SftpClient &client, const SftpExternalSnapshot &original, const QString &localPath,
                     const std::stop_token &token);

} // namespace ztermy::sftp
