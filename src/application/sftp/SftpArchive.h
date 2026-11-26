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
};

// Build a TAR in private local staging and publish it beside the selected
// entries using the existing SFTP channel. An existing destination is not replaced.
[[nodiscard]] std::expected<void, SftpArchiveError> createRemoteSftpTar(SftpClient &client,
                                                                        const std::vector<std::string> &sourcePaths,
                                                                        std::string_view destination,
                                                                        const std::stop_token &token);
} // namespace ztermy::sftp
