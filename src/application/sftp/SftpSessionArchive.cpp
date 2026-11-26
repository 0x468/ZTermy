#include "application/sftp/SftpArchive.h"
#include "application/sftp/SftpSession.h"
#include "domain/sftp/TransferBatch.h"

#include <utility>

namespace ztermy::sftp
{
namespace
{
QString archiveError(const SftpArchiveError reason)
{
    switch (reason)
    {
        case SftpArchiveError::Cancelled:
            return QStringLiteral("cancelled");
        case SftpArchiveError::InvalidSelection:
            return QStringLiteral("invalid");
        case SftpArchiveError::SourceChanged:
            return QStringLiteral("changed");
        case SftpArchiveError::DestinationExists:
            return QStringLiteral("exists");
        case SftpArchiveError::LocalIo:
            return QStringLiteral("local");
        case SftpArchiveError::RemoteIo:
            return QStringLiteral("remote");
        case SftpArchiveError::CompressionUnavailable:
            return QStringLiteral("compression-unavailable");
        case SftpArchiveError::CompressionFailed:
            return QStringLiteral("compression-failed");
    }
    return QStringLiteral("remote");
}
} // namespace

quint64 SftpSession::beginArchive(const QStringList &paths, const QString &name)
{
    if (!running() || m_archiveRequestId != 0 || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(maximumTransferSourceRoots))
        return 0;
    const auto trimmed = name.trimmed();
    if (!trimmed.endsWith(QStringLiteral(".tar"), Qt::CaseInsensitive)
        && !trimmed.endsWith(QStringLiteral(".tar.gz"), Qt::CaseInsensitive)
        && !trimmed.endsWith(QStringLiteral(".zip"), Qt::CaseInsensitive))
        return 0;
    const auto filename = trimmed.toUtf8().toStdString();
    if (!validRemoteName(filename) || filename.find_first_of("\\:") != std::string::npos)
        return 0;
    auto first = normalizeRemotePath(paths.front().toUtf8().toStdString());
    if (!first || *first == "/")
        return 0;
    const auto directory = parentRemotePath(*first);
    auto destination = joinRemotePath(directory, filename);
    if (!destination)
        return 0;
    auto cancellation = std::make_shared<std::stop_source>();
    const auto id = nextFileReadRequestId();
    CreateArchiveCommand command{.id = id, .destination = std::move(*destination), .cancellation = cancellation};
    command.sources.reserve(static_cast<std::size_t>(paths.size()));
    for (const auto &path : paths)
    {
        auto source = normalizeRemotePath(path.toUtf8().toStdString());
        if (!source || *source == "/" || *source == command.destination || parentRemotePath(*source) != directory)
            return 0;
        command.sources.push_back(std::move(*source));
    }
    if (enqueue(std::move(command)) != EnqueueResult::Accepted)
        return 0;
    m_archiveRequestId = id;
    m_archiveCancellation = std::move(cancellation);
    return id;
}

void SftpSession::cancelArchive(const quint64 requestId)
{
    if (requestId == m_archiveRequestId && m_archiveCancellation)
        m_archiveCancellation->request_stop();
}

void SftpSession::clearArchive() noexcept
{
    m_archiveRequestId = 0;
    if (m_archiveCancellation)
        m_archiveCancellation->request_stop();
    m_archiveCancellation.reset();
}

void SftpSession::createArchiveOnWorker(SftpClient &client, const CreateArchiveCommand &command,
                                        const std::stop_token &sessionToken)
{
    const std::stop_callback cancelWithSession(sessionToken, [&] {
        command.cancellation->request_stop();
    });
    const auto result =
        createRemoteSftpArchive(client, command.sources, command.destination, command.cancellation->get_token());
    const QString reason = result ? QString{} : archiveError(result.error());
    if (!QMetaObject::invokeMethod(this, "deliverArchive", Qt::QueuedConnection, Q_ARG(quint64, command.id),
                                   Q_ARG(QString, reason)))
        qWarning("SFTP archive completion could not be queued to its owner thread");
}

void SftpSession::deliverArchive(const quint64 id, const QString &reason)
{
    if (m_archiveRequestId != id)
        return;
    clearArchive();
    emit archiveFinished(id, reason);
}
} // namespace ztermy::sftp
