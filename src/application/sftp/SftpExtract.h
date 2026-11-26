#pragma once

#include "ArchiveReader.h"

#include <string_view>

namespace ztermy::sftp
{
class SftpClient;

[[nodiscard]] ExtractResult extractRemoteArchive(SftpClient &client, std::string_view source,
                                                 std::string_view destination, const std::stop_token &token);
} // namespace ztermy::sftp
