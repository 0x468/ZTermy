#pragma once

#include "application/sftp/SftpClient.h"

namespace ztermy::sftp
{

[[nodiscard]] std::expected<void, ssh::SshTransportError> removeRemoteTree(SftpClient &client, std::string_view path,
                                                                           const std::stop_token &stopToken);

} // namespace ztermy::sftp
