#pragma once

#include "domain/sftp/SftpTypes.h"
#include "domain/ssh/SshHostKey.h"
#include "infrastructure/ssh/Libssh2Runtime.h"
#include "infrastructure/ssh/SshByteTransport.h"

#include <chrono>
#include <cstdint>
#include <expected>
#include <memory>
#include <optional>
#include <span>
#include <stop_token>
#include <string>
#include <string_view>
#include <vector>

namespace ztermy::ssh
{

enum class SshTransportErrorKind : std::uint8_t
{
    InitializationFailed,
    InvalidArgument,
    InvalidState,
    TimedOut,
    Cancelled,
    ConnectionLost,
    AuthenticationRejected,
    AuthenticationUnavailable,
    ProtocolError,
};

struct SshTransportError final
{
    SshTransportErrorKind kind = SshTransportErrorKind::ProtocolError;
    int libssh2Code = 0;
    int nativeCode = 0;

    [[nodiscard]] friend bool operator==(const SshTransportError &, const SshTransportError &) = default;
};

enum class AuxiliaryCommandProgress : std::uint8_t
{
    Pending,
    Output,
    Completed,
};

struct AuxiliaryCommandPollResult final
{
    AuxiliaryCommandProgress progress = AuxiliaryCommandProgress::Pending;
    std::size_t bytesRead = 0;
    int exitStatus = 0;
};

enum class SftpWriteDisposition : std::uint8_t
{
    CreateNew,
    Replace,
    OpenOrCreate,
    CreatePrivate,
};

enum class SftpRenameDisposition : std::uint8_t
{
    NoReplace,
    ReplaceAtomically,
};

struct SshTerminalEnvironment final
{
    std::string_view name;
    std::string_view value;
    bool required = true;
};

struct SshForwardingChannel final
{
    std::uint64_t id = 0;

    [[nodiscard]] friend bool operator==(const SshForwardingChannel &, const SshForwardingChannel &) = default;
};

struct SshRemoteForwardListener final
{
    std::uint64_t id = 0;
    std::uint16_t boundPort = 0;

    [[nodiscard]] friend bool operator==(const SshRemoteForwardListener &, const SshRemoteForwardListener &) = default;
};

class Libssh2Session final
{
public:
    [[nodiscard]] static std::expected<std::unique_ptr<Libssh2Session>, SshTransportError> create() noexcept;

    ~Libssh2Session();

    Libssh2Session(const Libssh2Session &) = delete;
    Libssh2Session &operator=(const Libssh2Session &) = delete;
    Libssh2Session(Libssh2Session &&) = delete;
    Libssh2Session &operator=(Libssh2Session &&) = delete;

    [[nodiscard]] std::expected<void, SshTransportError> handshake(SshByteTransport &transport,
                                                                   std::chrono::milliseconds timeout,
                                                                   const std::stop_token &stopToken = {}) noexcept;

    [[nodiscard]] bool handshakeComplete() const noexcept;
    [[nodiscard]] std::expected<ObservedHostKey, SshTransportError> hostKey() const noexcept;
    [[nodiscard]] std::expected<HostKeyTrust, SshTransportError>
    verifyHostKey(const SshEndpoint &endpoint, std::span<const KnownHostEntry> knownHosts) noexcept;

    [[nodiscard]] std::expected<void, SshTransportError>
    authenticateWithPassword(SshByteTransport &transport, std::string_view username, std::string_view password,
                             std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    authenticateWithPrivateKeyFile(SshByteTransport &transport, std::string_view username,
                                   std::string_view privateKeyPath, std::string_view publicKeyPath,
                                   std::string_view passphrase, std::chrono::milliseconds timeout,
                                   const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    authenticateWithAgent(SshByteTransport &transport, std::string_view username, std::chrono::milliseconds timeout,
                          const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] bool authenticated() const noexcept;

    [[nodiscard]] std::expected<void, SshTransportError>
    openDirectTcpip(SshByteTransport &transport, std::string_view host, std::uint16_t port,
                    std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<std::size_t, SshByteTransportError> readDirectTcpip(std::span<char> output) noexcept;
    [[nodiscard]] std::expected<std::size_t, SshByteTransportError>
    writeDirectTcpip(std::span<const char> input) noexcept;
    [[nodiscard]] std::expected<void, SshByteTransportError>
    waitDirectTcpip(SshByteTransport &transport, std::chrono::steady_clock::time_point deadline,
                    const std::stop_token &stopToken = {}, std::uintptr_t interruptHandle = 0) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    closeDirectTcpip(SshByteTransport &transport, std::chrono::milliseconds timeout,
                     const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] bool directTcpipOpen() const noexcept;

    [[nodiscard]] std::expected<SshForwardingChannel, SshTransportError>
    openForwardingChannel(SshByteTransport &transport, std::string_view host, std::uint16_t port,
                          std::string_view originatorHost, std::uint16_t originatorPort,
                          std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<std::size_t, SshByteTransportError>
    readForwardingChannel(SshForwardingChannel channel, std::span<char> output) noexcept;
    [[nodiscard]] std::expected<std::size_t, SshByteTransportError>
    writeForwardingChannel(SshForwardingChannel channel, std::span<const char> input) noexcept;
    [[nodiscard]] bool forwardingChannelEof(SshForwardingChannel channel) const noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    sendForwardingChannelEof(SshByteTransport &transport, SshForwardingChannel channel,
                             std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    closeForwardingChannel(SshByteTransport &transport, SshForwardingChannel channel, std::chrono::milliseconds timeout,
                           const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<SshRemoteForwardListener, SshTransportError>
    openRemoteForwardListener(SshByteTransport &transport, std::string_view bindHost, std::uint16_t port,
                              std::uint32_t queueSize, std::chrono::milliseconds timeout,
                              const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<std::optional<SshForwardingChannel>, SshTransportError>
    acceptRemoteForwardingChannel(SshRemoteForwardListener listener) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    closeRemoteForwardListener(SshByteTransport &transport, SshRemoteForwardListener listener,
                               std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshByteTransportError>
    waitForwardingIo(SshByteTransport &transport, std::chrono::steady_clock::time_point deadline,
                     const std::stop_token &stopToken = {}, std::uintptr_t interruptHandle = 0) noexcept;

    [[nodiscard]] std::expected<void, SshTransportError>
    openTerminal(SshByteTransport &transport, std::uint32_t columns, std::uint32_t rows, std::string_view terminalType,
                 std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    openTerminal(SshByteTransport &transport, std::uint32_t columns, std::uint32_t rows, std::string_view terminalType,
                 std::span<const SshTerminalEnvironment> environment, std::chrono::milliseconds timeout,
                 const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> configureKeepalive(std::uint32_t intervalSeconds) noexcept;
    [[nodiscard]] std::expected<int, SshTransportError> sendKeepalive() noexcept;
    // Includes protocol replies and auxiliary channels, not only PTY output.
    [[nodiscard]] std::chrono::steady_clock::time_point lastReceivedAt() const noexcept;
    // One non-blocking read: nullopt means no data yet, zero means EOF.
    [[nodiscard]] std::expected<std::optional<std::size_t>, SshTransportError>
    pollTerminal(SshByteTransport &transport, std::span<char> output, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<std::size_t, SshTransportError>
    readTerminal(SshByteTransport &transport, std::span<char> output, std::chrono::milliseconds timeout,
                 const std::stop_token &stopToken = {}, std::uintptr_t interruptEvent = 0) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> writeTerminal(SshByteTransport &transport,
                                                                       std::span<const char> input,
                                                                       std::chrono::milliseconds timeout,
                                                                       const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> resizeTerminal(SshByteTransport &transport,
                                                                        std::uint32_t columns, std::uint32_t rows,
                                                                        std::chrono::milliseconds timeout,
                                                                        const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> closeTerminal(SshByteTransport &transport,
                                                                       std::chrono::milliseconds timeout,
                                                                       const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] bool terminalOpen() const noexcept;

    [[nodiscard]] std::expected<void, SshTransportError> openSftp(SshByteTransport &transport,
                                                                  std::chrono::milliseconds timeout,
                                                                  const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<std::string, SshTransportError>
    canonicalizeSftpPath(SshByteTransport &transport, std::string_view remotePath, std::chrono::milliseconds timeout,
                         const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<std::vector<sftp::DirectoryEntry>, SshTransportError>
    listSftpDirectory(SshByteTransport &transport, std::string_view remotePath, std::chrono::milliseconds timeout,
                      const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    createSftpDirectory(SshByteTransport &transport, std::string_view remotePath, std::chrono::milliseconds timeout,
                        const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    renameSftpEntry(SshByteTransport &transport, std::string_view sourcePath, std::string_view destinationPath,
                    SftpRenameDisposition disposition, std::chrono::milliseconds timeout,
                    const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> setSftpEntryMode(SshByteTransport &transport,
                                                                          std::string_view path, std::uint32_t mode,
                                                                          std::chrono::milliseconds timeout,
                                                                          const std::stop_token &stopToken) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> removeSftpFile(SshByteTransport &transport,
                                                                        std::string_view remotePath,
                                                                        std::chrono::milliseconds timeout,
                                                                        const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    removeSftpDirectory(SshByteTransport &transport, std::string_view remotePath, std::chrono::milliseconds timeout,
                        const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    openSftpFileForRead(SshByteTransport &transport, std::string_view remotePath, std::chrono::milliseconds timeout,
                        const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    openSftpFileForWrite(SshByteTransport &transport, std::string_view remotePath, SftpWriteDisposition disposition,
                         std::chrono::milliseconds timeout, const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError>
    setOpenSftpFilePermissions(SshByteTransport &transport, std::uint32_t permissions, std::uint32_t owner,
                               std::uint32_t group, std::chrono::milliseconds timeout,
                               const std::stop_token &stopToken) noexcept;
    [[nodiscard]] std::expected<std::size_t, SshTransportError>
    readSftpFile(SshByteTransport &transport, std::span<char> output, std::chrono::milliseconds timeout,
                 const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> writeSftpFile(SshByteTransport &transport,
                                                                       std::span<const char> input,
                                                                       std::chrono::milliseconds timeout,
                                                                       const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> seekSftpFile(std::uint64_t offset) noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> closeSftpFile(SshByteTransport &transport,
                                                                       std::chrono::milliseconds timeout,
                                                                       const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] bool sftpFileOpen() const noexcept;
    [[nodiscard]] std::expected<void, SshTransportError> closeSftp(SshByteTransport &transport,
                                                                   std::chrono::milliseconds timeout,
                                                                   const std::stop_token &stopToken = {}) noexcept;
    [[nodiscard]] bool sftpOpen() const noexcept;

    // Auxiliary exec channels are advanced one non-blocking step at a time so
    // callers can interleave background queries with the interactive PTY.
    [[nodiscard]] std::expected<void, SshTransportError> startAuxiliaryCommand(std::string_view command) noexcept;
    [[nodiscard]] std::expected<AuxiliaryCommandPollResult, SshTransportError>
    pollAuxiliaryCommand(std::span<char> output) noexcept;
    void cancelAuxiliaryCommand() noexcept;
    [[nodiscard]] bool auxiliaryCommandActive() const noexcept;

private:
    struct ForwardingChannelEntry final
    {
        std::uint64_t id = 0;
        void *channel = nullptr;
    };

    struct RemoteForwardListenerEntry final
    {
        std::uint64_t id = 0;
        void *listener = nullptr;
    };

    enum class AuxiliaryCommandPhase : std::uint8_t
    {
        Idle,
        Opening,
        Requesting,
        Reading,
        Closing,
        Freeing,
    };

    Libssh2Session(std::unique_ptr<Libssh2Runtime> runtime, void *session) noexcept;
    [[nodiscard]] bool usesTransport(const SshByteTransport &transport) const noexcept;
    [[nodiscard]] void *forwardingChannel(std::uint64_t id) const noexcept;
    [[nodiscard]] void *remoteForwardListener(std::uint64_t id) const noexcept;

    std::unique_ptr<Libssh2Runtime> m_runtime;
    void *m_session = nullptr;
    SshByteTransport *m_transport = nullptr;
    std::chrono::steady_clock::time_point m_lastReceivedAt{};
    void *m_terminalChannel = nullptr;
    void *m_directTcpipChannel = nullptr;
    void *m_auxiliaryChannel = nullptr;
    void *m_sftp = nullptr;
    void *m_sftpFile = nullptr;
    std::string m_auxiliaryCommand;
    AuxiliaryCommandPhase m_auxiliaryPhase = AuxiliaryCommandPhase::Idle;
    int m_auxiliaryExitStatus = 0;
    std::vector<ForwardingChannelEntry> m_forwardingChannels;
    std::vector<RemoteForwardListenerEntry> m_remoteForwardListeners;
    std::uint64_t m_nextForwardingResourceId = 1;
    bool m_handshakeComplete = false;
    bool m_hostKeyVerified = false;
    bool m_authenticated = false;
};

} // namespace ztermy::ssh
