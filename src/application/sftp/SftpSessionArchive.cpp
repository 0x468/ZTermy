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
    }
    return QStringLiteral("remote");
}
} // namespace

quint64 SftpSession::beginTarArchive(const QStringList &paths, const QString &name)
{
    if (!running() || m_tarRequestId != 0 || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(maximumTransferSourceRoots))
        return 0;
    const auto filename = name.trimmed().toUtf8().toStdString();
    if (!validRemoteName(filename) || filename.find_first_of("\\:") != std::string::npos)
        return 0;
    auto first = normalizeRemotePath(paths.front().toUtf8().toStdString());
    if (!first || *first == "/")
        return 0;
    const auto directory = parentRemotePath(*first);
    auto destination = joinRemotePath(directory, filename.ends_with(".tar") ? filename : filename + ".tar");
    if (!destination)
        return 0;
    auto cancellation = std::make_shared<std::stop_source>();
    const auto id = nextFileReadRequestId();
    CreateTarCommand command{.id = id, .destination = std::move(*destination), .cancellation = cancellation};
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
    m_tarRequestId = id;
    m_tarCancellation = std::move(cancellation);
    return id;
}

void SftpSession::cancelTarArchive(const quint64 requestId)
{
    if (requestId == m_tarRequestId && m_tarCancellation)
        m_tarCancellation->request_stop();
}

void SftpSession::clearTarArchive() noexcept
{
    m_tarRequestId = 0;
    if (m_tarCancellation)
        m_tarCancellation->request_stop();
    m_tarCancellation.reset();
}

void SftpSession::createTarOnWorker(SftpClient &client, const CreateTarCommand &command,
                                    const std::stop_token &sessionToken)
{
    const std::stop_callback cancelWithSession(sessionToken, [&] {
        command.cancellation->request_stop();
    });
    const auto result =
        createRemoteSftpTar(client, command.sources, command.destination, command.cancellation->get_token());
    const QString reason = result ? QString{} : archiveError(result.error());
    if (!QMetaObject::invokeMethod(this, "deliverTarArchive", Qt::QueuedConnection, Q_ARG(quint64, command.id),
                                   Q_ARG(QString, reason)))
        qWarning("SFTP TAR completion could not be queued to its owner thread");
}

void SftpSession::deliverTarArchive(const quint64 id, const QString &reason)
{
    if (m_tarRequestId != id)
        return;
    clearTarArchive();
    emit tarArchiveFinished(id, reason);
}
} // namespace ztermy::sftp
