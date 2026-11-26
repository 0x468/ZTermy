#include "application/AppController.h"
#include "application/sftp/SftpBrowsePane.h"
#include "application/workbench/LocalFileBrowserController.h"

#include <QDir>
#include <QFileInfo>
#include <QUrl>
#include <QUuid>

#include <utility>
#include <vector>

namespace ztermy
{
namespace
{
std::string utf8String(const QString &value)
{
    return value.toUtf8().toStdString();
}

sftp::SftpBrowsePane *readyPane(QObject *object, const QObject *owner)
{
    auto *pane = qobject_cast<sftp::SftpBrowsePane *>(object);
    return pane && pane->parent() == owner && pane->state() == sftp::SftpBrowsePane::State::Ready ? pane : nullptr;
}

const workbench::LocalFileBrowserController *readyLocalPane(QObject *object)
{
    const auto *pane = qobject_cast<workbench::LocalFileBrowserController *>(object);
    return pane && !pane->busy() && pane->error().isEmpty() && QDir::isAbsolutePath(pane->path()) ? pane : nullptr;
}

bool directLocalChild(const QString &directory, const QString &path)
{
    return QDir::isAbsolutePath(path) && !path.contains(QChar::Null)
           && QFileInfo(QDir::cleanPath(path)).absolutePath() == directory;
}
} // namespace

QVariantList AppController::sftpTerminalSources() const
{
    QVariantList sources;
    for (const auto &tab : m_tabs)
    {
        if (tab->kind != TerminalTabKind::Ssh || !tab->running)
            continue;
        sources.push_back(
            QVariantMap{{QStringLiteral("sessionId"), tab->id},
                        {QStringLiteral("title"), tab->displayTitle(m_settings.allowTerminalTitleChanges)},
                        {QStringLiteral("identity"), tab->identity}});
    }
    return sources;
}

QObject *AppController::createSftpLocalPane(QObject *owner)
{
    return owner ? new workbench::LocalFileBrowserController(owner) : nullptr;
}

bool AppController::enqueueSftpWorkspaceTransfer(QObject *connection, QObject *localBrowser,
                                                 const QStringList &localSources)
{
    auto *pane = readyPane(connection, this);
    const auto *local = readyLocalPane(localBrowser);
    if (!pane || !local)
        return false;
    if (!localSources.isEmpty())
        return enqueueSftpWorkspaceDrop(localBrowser, connection, local->path(), pane->path(), localSources);
    return enqueueSftpWorkspaceDrop(connection, localBrowser, pane->path(), local->path(),
                                    pane->directoryModel()->selectedPaths());
}

bool AppController::enqueueSftpWorkspaceLocalCopy(QObject *source, QObject *target, const QStringList &paths)
{
    const auto *from = readyLocalPane(source);
    const auto *to = readyLocalPane(target);
    return from && to && enqueueSftpWorkspaceDrop(source, target, from->path(), to->path(), paths);
}

bool AppController::enqueueSftpWorkspaceRemoteCopy(QObject *source, QObject *target, const QString &path)
{
    const auto *from = readyPane(source, this);
    const auto *to = readyPane(target, this);
    if (!from || !to || from == to || !m_transferManager)
        return false;
    const auto sourcePath = sftp::normalizeRemotePath(utf8String(path));
    if (!sourcePath || *sourcePath == "/" || sftp::parentRemotePath(*sourcePath) != utf8String(from->path()))
        return false;
    const auto name = sourcePath->substr(sourcePath->find_last_of('/') + 1);
    const auto destination = sftp::joinRemotePath(utf8String(to->path()), name);
    const auto &origin = from->transferEndpoint();
    const auto &recipient = to->transferEndpoint();
    if (!destination || (origin.profileId == recipient.profileId && *sourcePath == *destination))
        return false;
    return m_transferManager
        ->enqueueRemoteCopy({.id = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
                             .endpointId = utf8String(origin.profileId),
                             .displayName = name,
                             .sourcePath = *sourcePath,
                             .destinationPath = *destination,
                             .filenameEncoding = utf8String(origin.filenameEncoding),
                             .destinationEndpointId = utf8String(recipient.profileId),
                             .destinationFilenameEncoding = utf8String(recipient.filenameEncoding),
                             .direction = sftp::TransferDirection::RemoteCopy},
                            origin.requestProvider, recipient.requestProvider)
        .has_value();
}

bool AppController::enqueueSftpWorkspaceRemoteBatch(QObject *source, QObject *target, const QStringList &paths)
{
    const auto *from = readyPane(source, this);
    const auto *to = readyPane(target, this);
    return from && to && enqueueSftpWorkspaceDrop(source, target, from->path(), to->path(), paths);
}

bool AppController::enqueueSftpWorkspaceUploadDrop(QObject *target, const QString &destinationDirectory,
                                                   const QStringList &urls)
{
    const auto *pane = readyPane(target, this);
    if (!pane)
        return false;
    const auto &endpoint = pane->transferEndpoint();
    return enqueueSftpExternalUpload(endpoint.profileId, endpoint.requestProvider, endpoint.filenameEncoding,
                                     pane->path(), destinationDirectory, urls);
}

bool AppController::enqueueSftpSidebarUploadDrop(QObject *session, const QString &destinationDirectory,
                                                 const QStringList &urls)
{
    const auto *tab = activeTab();
    if (!tab || tab->kind != TerminalTabKind::Ssh || !session || session != tab->sftpSession.get()
        || tab->sftpState != QStringLiteral("ready"))
        return false;
    return enqueueSftpExternalUpload(tab->sourceProfileId, terminalTransferRequestProvider(*tab),
                                     tab->sftpFilenameEncoding, tab->sftpPath, destinationDirectory, urls);
}

bool AppController::enqueueSftpExternalUpload(const QString &endpointId,
                                              const sftp::TransferRequestProvider &requestProvider,
                                              const QString &filenameEncoding, const QString &currentDirectory,
                                              const QString &destinationDirectory, const QStringList &urls)
{
    if (!m_transferBatchCoordinator || endpointId.isEmpty() || !requestProvider || urls.isEmpty()
        || urls.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;
    const auto current = sftp::normalizeRemotePath(utf8String(currentDirectory));
    const auto destination = sftp::normalizeRemotePath(utf8String(destinationDirectory));
    if (!current || !destination
        || (*current != "/" && *destination != *current && !destination->starts_with(*current + '/')))
        return false;

    std::vector<std::string> roots;
    roots.reserve(static_cast<std::size_t>(urls.size()));
    for (const auto &text : urls)
    {
        const QUrl url(text);
        if (!url.isLocalFile() || url.hasQuery() || url.hasFragment())
            return false;
        const QString path = QDir::fromNativeSeparators(url.toLocalFile());
        if (!QDir::isAbsolutePath(path) || path.contains(QChar::Null))
            return false;
        roots.push_back(utf8String(path));
    }
    const QString label = roots.size() == 1 ? QUrl(urls.front()).fileName() : tr("Upload %1 items").arg(urls.size());
    sftp::TransferPlanRequest request{
        .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
        .endpointId = utf8String(endpointId),
        .displayName = utf8String(label),
        .destinationRoot = *destination,
        .sourceRoots = std::move(roots),
        .direction = sftp::TransferBatchDirection::Upload,
    };
    return m_transferBatchCoordinator->enqueue(std::move(request), requestProvider, utf8String(filenameEncoding))
        .has_value();
}

bool AppController::enqueueSftpWorkspaceDrop(QObject *source, QObject *target, const QString &sourceDirectory,
                                             const QString &destinationDirectory, const QStringList &paths)
{
    if (source == target || !m_transferBatchCoordinator || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;

    const auto *fromRemote = readyPane(source, this);
    const auto *toRemote = readyPane(target, this);
    const auto *fromLocal = readyLocalPane(source);
    const auto *toLocal = readyLocalPane(target);
    if ((!fromRemote && !fromLocal) || (!toRemote && !toLocal))
        return false;
    const auto *origin = fromRemote ? &fromRemote->transferEndpoint() : nullptr;
    const auto *recipient = toRemote ? &toRemote->transferEndpoint() : nullptr;
    if ((origin && (origin->profileId.isEmpty() || !origin->requestProvider))
        || (recipient && (recipient->profileId.isEmpty() || !recipient->requestProvider)))
        return false;

    std::string remoteSource;
    if (fromRemote)
    {
        const auto normalized = sftp::normalizeRemotePath(utf8String(sourceDirectory));
        if (!normalized)
            return false;
        remoteSource = *normalized;
    }
    else if (!QDir::isAbsolutePath(sourceDirectory) || sourceDirectory.contains(QChar::Null))
    {
        return false;
    }
    std::string targetDirectory;
    if (toRemote)
    {
        const auto normalized = sftp::normalizeRemotePath(utf8String(destinationDirectory));
        const auto current = utf8String(toRemote->path());
        if (!normalized || (*normalized != current && sftp::parentRemotePath(*normalized) != current))
            return false;
        targetDirectory = *normalized;
    }
    else
    {
        const QString current = toLocal->path();
        if (destinationDirectory != current && !directLocalChild(current, destinationDirectory))
            return false;
        targetDirectory = utf8String(QDir::cleanPath(destinationDirectory));
    }
    const QString localSource = fromLocal ? QDir::cleanPath(sourceDirectory) : QString{};
    if (fromLocal && toLocal && utf8String(localSource) == targetDirectory)
        return false;

    std::vector<std::string> roots;
    roots.reserve(static_cast<std::size_t>(paths.size()));
    for (const auto &path : paths)
    {
        if (fromLocal)
        {
            if (!directLocalChild(localSource, path))
                return false;
            roots.push_back(utf8String(path));
            continue;
        }

        auto root = sftp::normalizeRemotePath(utf8String(path));
        if (!root || *root == "/" || sftp::parentRemotePath(*root) != remoteSource)
            return false;
        if (recipient && origin->profileId == recipient->profileId
            && (targetDirectory == remoteSource || targetDirectory == *root
                || targetDirectory.starts_with(*root + '/')))
            return false;
        roots.push_back(std::move(*root));
    }

    using Direction = sftp::TransferBatchDirection;
    const auto direction = origin ? (recipient ? Direction::RemoteCopy : Direction::Download)
                                  : (recipient ? Direction::Upload : Direction::LocalCopy);
    const auto count = paths.size();
    const QString label = direction == Direction::Upload     ? tr("Upload %1 items").arg(count)
                          : direction == Direction::Download ? tr("Download %1 items").arg(count)
                                                             : tr("Copy %1 items").arg(count);
    const auto *primary = origin ? origin : recipient;
    sftp::TransferPlanRequest request{
        .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
        .endpointId = primary ? utf8String(primary->profileId) : std::string{},
        .destinationEndpointId = origin && recipient ? utf8String(recipient->profileId) : std::string{},
        .displayName = utf8String(label),
        .destinationRoot = std::move(targetDirectory),
        .sourceRoots = std::move(roots),
        .direction = direction,
    };
    if (!primary)
        return m_transferBatchCoordinator->enqueue(std::move(request), {}, "utf-8").has_value();
    if (origin && recipient)
        return m_transferBatchCoordinator
            ->enqueue(std::move(request), origin->requestProvider, utf8String(origin->filenameEncoding),
                      recipient->requestProvider, utf8String(recipient->filenameEncoding))
            .has_value();
    return m_transferBatchCoordinator
        ->enqueue(std::move(request), primary->requestProvider, utf8String(primary->filenameEncoding))
        .has_value();
}

} // namespace ztermy
