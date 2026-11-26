#include "application/sftp/SftpArchive.h"
#include "application/sftp/SftpExtract.h"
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

QString extractionError(const ExtractError reason)
{
    switch (reason)
    {
        case ExtractError::Cancelled:
            return QStringLiteral("cancelled");
        case ExtractError::InvalidSelection:
            return QStringLiteral("invalid");
        case ExtractError::InvalidArchive:
            return QStringLiteral("invalid-archive");
        case ExtractError::UnsafePath:
        case ExtractError::UnsupportedMember:
            return QStringLiteral("unsafe-archive");
        case ExtractError::LimitExceeded:
            return QStringLiteral("archive-limit");
        case ExtractError::DestinationExists:
            return QStringLiteral("exists");
        case ExtractError::LocalIo:
            return QStringLiteral("local");
        case ExtractError::RemoteIo:
            return QStringLiteral("remote");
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
    std::vector<std::string> sources;
    sources.reserve(static_cast<std::size_t>(paths.size()));
    for (const auto &path : paths)
    {
        auto source = normalizeRemotePath(path.toUtf8().toStdString());
        if (!source || *source == "/" || *source == *destination || parentRemotePath(*source) != directory)
            return 0;
        sources.push_back(std::move(*source));
    }
    return queueArchive(std::move(sources), std::move(*destination));
}

quint64 SftpSession::beginExtraction(const QString &path, const QString &name)
{
    if (!running() || m_archiveRequestId != 0)
        return 0;
    if (!path.endsWith(QStringLiteral(".tar"), Qt::CaseInsensitive)
        && !path.endsWith(QStringLiteral(".tar.gz"), Qt::CaseInsensitive)
        && !path.endsWith(QStringLiteral(".tgz"), Qt::CaseInsensitive)
        && !path.endsWith(QStringLiteral(".zip"), Qt::CaseInsensitive))
        return 0;
    const auto folderName = name.trimmed().toUtf8().toStdString();
    if (!validRemoteName(folderName) || folderName.find_first_of("\\:") != std::string::npos)
        return 0;
    auto source = normalizeRemotePath(path.toUtf8().toStdString());
    if (!source || *source == "/")
        return 0;
    auto destination = joinRemotePath(parentRemotePath(*source), folderName);
    if (!destination || *destination == *source)
        return 0;
    return queueArchive(std::move(*source), std::move(*destination));
}

quint64 SftpSession::queueArchive(ArchiveSources sources, std::string destination)
{
    auto cancellation = std::make_shared<std::stop_source>();
    const auto id = nextFileReadRequestId();
    if (enqueue(ArchiveCommand{.id = id,
                               .sources = std::move(sources),
                               .destination = std::move(destination),
                               .cancellation = cancellation})
        != EnqueueResult::Accepted)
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

void SftpSession::archiveOnWorker(SftpClient &client, const ArchiveCommand &command,
                                  const std::stop_token &sessionToken)
{
    const std::stop_callback cancelWithSession(sessionToken, [&] {
        command.cancellation->request_stop();
    });
    const auto token = command.cancellation->get_token();
    QString reason;
    if (const auto *sources = std::get_if<std::vector<std::string>>(&command.sources))
    {
        if (const auto result = createRemoteSftpArchive(client, *sources, command.destination, token); !result)
            reason = archiveError(result.error());
    }
    else if (const auto result =
                 extractRemoteArchive(client, std::get<std::string>(command.sources), command.destination, token);
             !result)
    {
        reason = extractionError(result.error());
    }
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
