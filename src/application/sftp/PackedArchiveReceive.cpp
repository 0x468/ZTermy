#include "PackedArchiveReceive.h"

#include <QScopeGuard>

#include <array>
#include <chrono>

namespace ztermy::sftp
{
using namespace std::chrono_literals;

std::expected<void, PackedReceiveError> receivePackedArchive(ssh::SshConnectionRequest &request,
                                                             const ssh::SshConnectionCallbacks &callbacks,
                                                             const PackedDownloadPlan &plan, QIODevice &output,
                                                             const std::stop_token &token)
{
    using Error = PackedReceiveError;
    using ssh::AuxiliaryCommandProgress;
    constexpr std::size_t chunkSize = std::size_t{64} * 1024;
    constexpr auto inputLimit = 16ULL * 1024 * 1024 * 1024;
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    auto connection = ssh::establishAuthenticatedSshConnection(request, callbacks, token);
    if (!connection)
        return std::unexpected(token.stop_requested() ? Error::Cancelled : Error::Connection);
    auto &session = *connection->session;
    if (!session.startAuxiliaryCommand(plan.command))
        return std::unexpected(Error::Unavailable);
    const auto cancel = qScopeGuard([&] {
        session.cancelAuxiliaryCommand();
    });
    std::array<char, chunkSize> buffer{};
    std::uint64_t received = 0;
    auto deadline = std::chrono::steady_clock::now() + 20s;
    while (!token.stop_requested())
    {
        const auto response = session.pollAuxiliaryCommand(buffer);
        if (!response)
            return std::unexpected(received == 0 && response.error().kind == ssh::SshTransportErrorKind::ProtocolError
                                       ? Error::Unavailable
                                       : Error::Failed);
        if (response->progress == AuxiliaryCommandProgress::Completed)
        {
            if (response->exitStatus == 0 && received != 0)
                return {};
            if (response->exitStatus != 0 && received == 0)
                return std::unexpected(Error::Unavailable);
            return std::unexpected(Error::Failed);
        }
        if (response->progress == AuxiliaryCommandProgress::Output)
        {
            if (response->bytesRead > inputLimit - received)
                return std::unexpected(Error::LimitExceeded);
            const auto count = static_cast<qint64>(response->bytesRead);
            if (output.write(buffer.data(), count) != count)
                return std::unexpected(Error::LocalIo);
            received += response->bytesRead;
            deadline = std::chrono::steady_clock::now() + 20s;
            continue;
        }
        if (!session.waitForwardingIo(*connection->transport, deadline, token))
            return std::unexpected(token.stop_requested() ? Error::Cancelled : Error::Failed);
    }
    return std::unexpected(Error::Cancelled);
}
} // namespace ztermy::sftp
