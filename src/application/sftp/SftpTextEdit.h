#pragma once

#include "application/sftp/SftpClient.h"

#include <QByteArray>

namespace ztermy::sftp
{

inline constexpr qsizetype maximumEditableSftpBytes = qsizetype{64} * 1024;

enum class SftpTextEditError : std::uint8_t
{
    InvalidText,
    UnsupportedFile,
    Changed,
    RemoteIo,
    Cancelled,
};

struct SftpTextSnapshot final
{
    std::string path;
    QByteArray bytes;
    DirectoryEntry metadata;
};

[[nodiscard]] std::expected<SftpTextSnapshot, SftpTextEditError> loadSftpText(SftpClient &client, std::string_view path,
                                                                              const std::stop_token &token);

[[nodiscard]] std::expected<void, SftpTextEditError> saveSftpText(SftpClient &client, const SftpTextSnapshot &original,
                                                                  const QByteArray &edited,
                                                                  const std::stop_token &token);

} // namespace ztermy::sftp
