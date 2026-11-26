#pragma once

#include "application/sftp/SftpClient.h"

namespace ztermy::sftp
{
enum class SftpArchiveError : std::uint8_t
{
    Cancelled,
    InvalidSelection,
    SourceChanged,
    DestinationExists,
    LocalIo,
    RemoteIo,
    CompressionUnavailable,
    CompressionFailed,
};

// The destination extension chooses TAR, TAR.GZ, or ZIP. Compression runs
// locally; the same SFTP no-replace publication applies to every format.
[[nodiscard]] std::expected<void, SftpArchiveError> createRemoteSftpArchive(SftpClient &client,
                                                                            const std::vector<std::string> &sourcePaths,
                                                                            std::string_view destination,
                                                                            const std::stop_token &token);
} // namespace ztermy::sftp
