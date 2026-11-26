#pragma once

#include <libssh2.h>
#include "infrastructure/ssh/Libssh2Session.h"

namespace ztermy::ssh::detail
{

[[nodiscard]] inline ztermy::ssh::SocketIoInterest blockedInterest(LIBSSH2_SESSION *session) noexcept
{
    const int directions = libssh2_session_block_directions(session);
    const bool wantsRead = (directions & LIBSSH2_SESSION_BLOCK_INBOUND) != 0;
    const bool wantsWrite = (directions & LIBSSH2_SESSION_BLOCK_OUTBOUND) != 0;

    if (wantsRead && !wantsWrite)
    {
        return ztermy::ssh::SocketIoInterest::Read;
    }
    if (wantsWrite && !wantsRead)
    {
        return ztermy::ssh::SocketIoInterest::Write;
    }
    return wantsRead && wantsWrite ? ztermy::ssh::SocketIoInterest::ReadWrite : ztermy::ssh::SocketIoInterest::Read;
}

[[nodiscard]] inline std::expected<void, ztermy::ssh::SshTransportError>
waitForSessionIo(ztermy::ssh::SshByteTransport &transport, LIBSSH2_SESSION *session,
                 const std::chrono::steady_clock::time_point deadline, const std::stop_token &stopToken,
                 const std::uintptr_t interruptEvent = 0) noexcept
{
    using ztermy::ssh::SshByteTransportErrorKind;
    using ztermy::ssh::SshTransportError;
    using ztermy::ssh::SshTransportErrorKind;

    auto ready = transport.waitUntilReady(blockedInterest(session), deadline, stopToken, interruptEvent);
    if (ready)
    {
        return {};
    }

    switch (ready.error().kind)
    {
        case SshByteTransportErrorKind::TimedOut:
            return std::unexpected(SshTransportError{.kind = SshTransportErrorKind::TimedOut});
        case SshByteTransportErrorKind::Cancelled:
            return std::unexpected(SshTransportError{.kind = SshTransportErrorKind::Cancelled});
        case SshByteTransportErrorKind::WouldBlock:
        case SshByteTransportErrorKind::Closed:
        case SshByteTransportErrorKind::SystemError:
            return std::unexpected(SshTransportError{
                .kind = SshTransportErrorKind::ConnectionLost,
                .nativeCode = ready.error().nativeCode,
            });
    }
    return std::unexpected(SshTransportError{.kind = SshTransportErrorKind::ConnectionLost});
}

} // namespace ztermy::ssh::detail
