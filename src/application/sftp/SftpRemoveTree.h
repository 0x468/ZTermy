#pragma once

#include "application/sftp/SftpClient.h"

#include <span>

namespace ztermy::sftp
{

[[nodiscard]] std::expected<void, ssh::SshTransportError> removeRemoteSelection(SftpClient &client,
                                                                                std::string_view directory,
                                                                                std::span<const std::string> paths,
                                                                                const std::stop_token &stopToken);

} // namespace ztermy::sftp
