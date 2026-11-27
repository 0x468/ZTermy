#pragma once

#include "PackedDownloadPlan.h"
#include "application/ssh/SshConnectionBootstrap.h"

#include <QIODevice>

namespace ztermy::sftp
{
enum class PackedReceiveError : std::uint8_t
{
    Cancelled,
    Connection,
    Unavailable,
    Failed,
    LocalIo,
    LimitExceeded
};

[[nodiscard]] std::expected<void, PackedReceiveError>
receivePackedArchive(ssh::SshConnectionRequest &request, const ssh::SshConnectionCallbacks &callbacks,
                     const PackedDownloadPlan &plan, QIODevice &output, const std::stop_token &token);
} // namespace ztermy::sftp
