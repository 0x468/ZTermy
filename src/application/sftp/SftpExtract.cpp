#include "SftpExtract.h"

#include "application/sftp/SftpClient.h"

#include <QScopeGuard>
#include <QTemporaryFile>
#include <QUuid>

#include <array>
#include <ranges>
#include <utility>

namespace ztermy::sftp
{
namespace
{
constexpr std::uint64_t inputLimit = 16ULL * 1024 * 1024 * 1024;
constexpr std::uint64_t outputLimit = 64ULL * 1024 * 1024 * 1024;
constexpr std::size_t chunkSize = std::size_t{64} * 1024;

ExtractError remoteError(const ssh::SshTransportError &error)
{
    return error.kind == ssh::SshTransportErrorKind::Cancelled ? ExtractError::Cancelled : ExtractError::RemoteIo;
}

ExtractResult download(SftpClient &client, const std::string &source, QTemporaryFile &spool,
                       const std::stop_token &token)
{
    const auto before = client.statEntry(source, token);
    if (!before)
        return std::unexpected(remoteError(before.error()));
    if (!*before || (*before)->type != EntryType::RegularFile)
        return std::unexpected(ExtractError::InvalidSelection);
    const auto expected = (*before)->size;
    if (expected > inputLimit)
        return std::unexpected(ExtractError::LimitExceeded);
    if (const auto opened = client.openFileForRead(source, token); !opened)
        return std::unexpected(remoteError(opened.error()));
    auto closeOnError = qScopeGuard([&] {
        [[maybe_unused]] const auto closed = client.closeFile({});
    });
    std::array<char, chunkSize> buffer{};
    std::uint64_t remaining = expected;
    for (;;)
    {
        if (token.stop_requested())
            return std::unexpected(ExtractError::Cancelled);
        const auto read = client.readFile(buffer, token);
        if (!read)
            return std::unexpected(remoteError(read.error()));
        if (*read > remaining || *read > buffer.size())
            return std::unexpected(ExtractError::InvalidArchive);
        if (*read == 0)
            break;
        const auto count = static_cast<qint64>(*read);
        if (spool.write(buffer.data(), count) != count)
            return std::unexpected(ExtractError::LocalIo);
        remaining -= *read;
    }
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    closeOnError.dismiss();
    const auto after = client.statEntry(source, token);
    if (!after)
        return std::unexpected(remoteError(after.error()));
    if (remaining != 0 || !*after || (*after)->type != EntryType::RegularFile || (*after)->size != expected
        || (*after)->modifiedUtcSeconds != (*before)->modifiedUtcSeconds)
        return std::unexpected(ExtractError::InvalidArchive);
    if (!spool.flush())
        return std::unexpected(ExtractError::LocalIo);
    return {};
}

class RemoteTree final : public ArchiveSink
{
public:
    RemoteTree(SftpClient &client, std::string stage, const std::stop_token &token)
        : m_client(client), m_stage(std::move(stage)), m_token(token)
    {
    }
    ~RemoteTree() override
    {
        if (m_open)
        {
            [[maybe_unused]] const auto closed = m_client.closeFile({});
        }
        if (!m_stageOwned)
            return;
        for (const auto &[path, directory] : std::views::reverse(m_created))
        {
            const auto removed = m_client.removeEntry(path, directory, {});
            if (!removed
                && (removed.error().kind == ssh::SshTransportErrorKind::ConnectionLost
                    || removed.error().kind == ssh::SshTransportErrorKind::TimedOut))
                return;
        }
        [[maybe_unused]] const auto removed = m_client.removeEntry(m_stage, true, {});
    }

    [[nodiscard]] ExtractResult start()
    {
        if (const auto created = m_client.createDirectory(m_stage, m_token); !created)
            return std::unexpected(remoteError(created.error()));
        m_stageOwned = true;
        if (const auto mode = m_client.setEntryMode(m_stage, 0700, m_token); !mode)
            return std::unexpected(remoteError(mode.error()));
        return {};
    }

    [[nodiscard]] ExtractResult begin(const std::string_view path, const bool directory) override
    {
        auto fullPath = m_stage + "/" + std::string(path);
        const auto result = directory ? m_client.createDirectory(fullPath, m_token)
                                      : m_client.openFileForWrite(fullPath, false, m_token);
        if (!result)
            return std::unexpected(remoteError(result.error()));
        m_open = !directory;
        m_created.emplace_back(std::move(fullPath), directory);
        return {};
    }
    [[nodiscard]] ExtractResult write(const std::span<const char> bytes) override
    {
        if (const auto result = m_client.writeFile(bytes, m_token); !result)
            return std::unexpected(remoteError(result.error()));
        return {};
    }
    [[nodiscard]] ExtractResult finishFile() override
    {
        if (const auto result = m_client.closeFile(m_token); !result)
            return std::unexpected(remoteError(result.error()));
        m_open = false;
        return {};
    }
    [[nodiscard]] ExtractResult publish(const std::string &destination)
    {
        if (m_token.stop_requested())
            return std::unexpected(ExtractError::Cancelled);
        if (const auto result = m_client.renameEntry(m_stage, destination, false, m_token); !result)
        {
            const auto existing = m_client.statEntry(destination, m_token);
            return std::unexpected(existing && *existing ? ExtractError::DestinationExists
                                                         : remoteError(result.error()));
        }
        m_stageOwned = false;
        return {};
    }

private:
    SftpClient &m_client;
    std::string m_stage;
    const std::stop_token &m_token;
    std::vector<std::pair<std::string, bool>> m_created;
    bool m_open = false;
    bool m_stageOwned = false;
};
} // namespace

ExtractResult extractRemoteArchive(SftpClient &client, const std::string_view source, const std::string_view output,
                                   const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(ExtractError::Cancelled);
    const auto path = normalizeRemotePath(source);
    const auto destination = normalizeRemotePath(output);
    if (!path || *path == "/" || !destination || *destination == "/" || *destination != output || *destination == *path)
        return std::unexpected(ExtractError::InvalidSelection);
    const auto parent = parentRemotePath(*path);
    if (parentRemotePath(*destination) != parent)
        return std::unexpected(ExtractError::InvalidSelection);
    const auto existing = client.statEntry(*destination, token);
    if (!existing)
        return std::unexpected(remoteError(existing.error()));
    if (*existing)
        return std::unexpected(ExtractError::DestinationExists);
    QTemporaryFile spool;
    if (!spool.open())
        return std::unexpected(ExtractError::LocalIo);
    if (const auto downloaded = download(client, *path, spool, token); !downloaded)
        return downloaded;
    const std::filesystem::path spoolPath(spool.fileName().toStdWString());
    spool.close();
    const auto name = ".ztermy-extract-" + QUuid::createUuid().toString(QUuid::Id128).toStdString();
    const auto stage = joinRemotePath(parent, name);
    if (!stage)
        return std::unexpected(ExtractError::InvalidSelection);
    RemoteTree sink(client, *stage, token);
    if (const auto started = sink.start(); !started)
        return started;
    if (const auto unpacked = readArchive(spoolPath, sink, token, outputLimit); !unpacked)
        return unpacked;
    return sink.publish(*destination);
}
} // namespace ztermy::sftp
