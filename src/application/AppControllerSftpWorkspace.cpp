#include "application/AppController.h"
#include "application/sftp/SftpBrowsePane.h"
#include "application/sftp/TransferredSourceTrees.h"
#include "application/workbench/LocalFileBrowserController.h"

#include <QClipboard>
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QUrl>
#include <QUuid>

#include <algorithm>
#include <map>
#include <optional>
#include <set>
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

workbench::LocalFileBrowserController *readyLocalPane(QObject *object)
{
    auto *pane = qobject_cast<workbench::LocalFileBrowserController *>(object);
    return pane && !pane->busy() && pane->error().isEmpty() && QDir::isAbsolutePath(pane->path()) ? pane : nullptr;
}

bool directLocalChild(const QString &directory, const QString &path)
{
    return QDir::isAbsolutePath(path) && !path.contains(QChar::Null)
           && QFileInfo(QDir::cleanPath(path)).absolutePath() == directory;
}

struct RemoteWorkspaceEndpoint final
{
    sftp::SftpBrowsePane::TransferEndpoint transfer;
    QString currentDirectory;
    sftp::SftpSession *session;
    sftp::SftpBrowsePane *pane = nullptr;
};

bool visibleTreeDescendant(sftp::SftpBrowsePane *pane, const std::string &root, const std::string &path,
                           const bool directoryOnly = false)
{
    return pane && path != root && (root == "/" || path.starts_with(root + '/'))
           && pane->directoryModel()->isVisibleTreeEntry(path, directoryOnly);
}

std::optional<std::vector<std::string>> localFileDropRoots(const QStringList &urls)
{
    if (urls.isEmpty() || urls.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return std::nullopt;
    std::vector<std::string> roots;
    roots.reserve(static_cast<std::size_t>(urls.size()));
    for (const auto &text : urls)
    {
        const QUrl url(text);
        if (!url.isLocalFile() || url.hasQuery() || url.hasFragment())
            return std::nullopt;
        const QString path = QDir::fromNativeSeparators(url.toLocalFile());
        if (!QDir::isAbsolutePath(path) || path.contains(QChar::Null))
            return std::nullopt;
        roots.push_back(utf8String(QDir::cleanPath(path)));
    }
    return roots;
}

bool enqueueExternalUpload(sftp::TransferBatchCoordinator *coordinator, const QString &endpointId,
                           const sftp::TransferRequestProvider &requestProvider, const QString &filenameEncoding,
                           const QString &currentDirectory, const QString &destinationDirectory,
                           const QStringList &urls)
{
    if (!coordinator || endpointId.isEmpty() || !requestProvider)
        return false;
    const auto current = sftp::normalizeRemotePath(utf8String(currentDirectory));
    const auto destination = sftp::normalizeRemotePath(utf8String(destinationDirectory));
    if (!current || !destination
        || (*current != "/" && *destination != *current && !destination->starts_with(*current + '/')))
        return false;
    auto roots = localFileDropRoots(urls);
    if (!roots)
        return false;
    const QString label =
        roots->size() == 1 ? QUrl(urls.front()).fileName() : AppController::tr("Upload %1 items").arg(urls.size());
    sftp::TransferPlanRequest request{
        .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
        .endpointId = utf8String(endpointId),
        .displayName = utf8String(label),
        .destinationRoot = *destination,
        .sourceRoots = std::move(*roots),
        .direction = sftp::TransferBatchDirection::Upload,
    };
    return coordinator->enqueue(std::move(request), requestProvider, utf8String(filenameEncoding)).has_value();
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
    if (owner == nullptr)
        return nullptr;
    auto *places = findChild<workbench::LocalDirectoryPlaces *>(Qt::FindDirectChildrenOnly);
    if (places == nullptr)
    {
        const auto directory = QFileInfo(m_settingsStore.filePath()).dir();
        places = new workbench::LocalDirectoryPlaces(directory.filePath(QStringLiteral("local_sftp_places.ini")), this);
    }
    auto *pane = new workbench::LocalFileBrowserController(owner);
    pane->bindPlaces(places);
    return pane;
}

QObject *AppController::openSftpBrowsePane(const QString &sourceId, const bool fromTerminal)
{
    if (m_shutdownStarted)
        return nullptr;
    setCredentialOperationError({});
    QString initialPath;
    QString profileId = sourceId;
    QString filenameEncoding = QStringLiteral("utf-8");
    sftp::TransferRequestProvider provider;
    std::optional<ssh::SshConnectionRequest> request;
    if (fromTerminal)
    {
        const TerminalTab *tab = findTab(sourceId);
        if (tab == nullptr || tab->kind != TerminalTabKind::Ssh || !tab->running)
            return nullptr;
        provider = terminalTransferRequestProvider(*tab);
        auto resolved = provider();
        if (!resolved)
        {
            setCredentialOperationError(
                resolved.error() == sftp::TransferCredentialError::Locked
                    ? tr("Unlock the credential vault to browse remote files.")
                    : tr("This SSH session needs a saved credential before remote files can be opened."));
            return nullptr;
        }
        request = std::move(*resolved);
        if (tab->sftpHasListing)
            initialPath = tab->sftpPath;
        profileId = tab->sourceProfileId;
        filenameEncoding = tab->sftpFilenameEncoding;
    }
    else
    {
        const auto profile = std::ranges::find(m_profiles, utf8String(sourceId), &ssh::SshProfile::id);
        if (profile == m_profiles.end())
            return nullptr;
        request = connectionRequestForProfile(*profile);
        if (!request)
            return nullptr;
        provider = transferRequestProvider(profileId);
        if (const auto *saved = workbench::findProfileWorkspaceState(m_workspaceState, profile->id))
            filenameEncoding = QString::fromStdString(saved->sftpFilenameEncoding);
    }

    return makeSftpBrowsePane(std::move(*request), initialPath, profileId, std::move(provider), filenameEncoding);
}

QObject *AppController::reopenSftpBrowsePane(QObject *current, const QString &encoding)
{
    if (m_shutdownStarted)
        return nullptr;
    setCredentialOperationError({});
    auto *pane = qobject_cast<sftp::SftpBrowsePane *>(current);
    if (!pane || pane->parent() != this || pane->mutationPending()
        || (pane->state() != sftp::SftpBrowsePane::State::Ready
            && pane->state() != sftp::SftpBrowsePane::State::DirectoryError)
        || (encoding != QStringLiteral("utf-8") && encoding != QStringLiteral("gb18030")))
        return nullptr;
    const auto &endpoint = pane->transferEndpoint();
    if (!endpoint.requestProvider || encoding == endpoint.filenameEncoding)
        return nullptr;
    auto request = endpoint.requestProvider();
    if (!request)
    {
        setCredentialOperationError(
            request.error() == sftp::TransferCredentialError::Locked
                ? tr("Unlock the credential vault to browse remote files.")
                : tr("This SSH session needs a saved credential before remote files can be opened."));
        return nullptr;
    }
    auto path = pane->path();
    if (std::ranges::any_of(std::as_const(path), [](QChar character) {
            return character.unicode() > 127;
        }))
        path.clear();
    return makeSftpBrowsePane(std::move(*request), path, endpoint.profileId, endpoint.requestProvider, encoding);
}

QObject *AppController::makeSftpBrowsePane(ssh::SshConnectionRequest request, const QString &initialPath,
                                           const QString &profileId, sftp::TransferRequestProvider provider,
                                           const QString &filenameEncoding)
{
    auto pane = std::make_unique<sftp::SftpBrowsePane>(sftp::SftpClientFactory{}, this);
    pane->bindTransferEndpoint(
        {.profileId = profileId, .requestProvider = std::move(provider), .filenameEncoding = filenameEncoding});
    if (!profileId.isEmpty())
    {
        pane->bindPlaces(
            [this, profileId](const bool bookmarks) {
                const auto *state = workbench::findProfileWorkspaceState(m_workspaceState, utf8String(profileId));
                QStringList result;
                if (state)
                {
                    const auto &paths = bookmarks ? state->bookmarkedRemotePaths : state->recentRemotePaths;
                    result.reserve(static_cast<qsizetype>(paths.size()));
                    for (const auto &path : paths)
                        result.push_back(QString::fromStdString(path));
                }
                return result;
            },
            [this, profileId](const QString &path, const bool bookmark) {
                const auto key = utf8String(profileId);
                if (std::ranges::find(m_profiles, key, &ssh::SshProfile::id) == m_profiles.end())
                    return false;
                const auto value = utf8String(path);
                const auto *saved = workbench::findProfileWorkspaceState(m_workspaceState, key);
                if (!bookmark && saved && !saved->recentRemotePaths.empty()
                    && saved->recentRemotePaths.front() == value)
                    return true;
                auto candidate = m_workspaceState;
                auto &state = workbench::ensureProfileWorkspaceState(candidate, key);
                if (bookmark)
                    (void)workbench::toggleBookmarkedRemotePath(state, value);
                else
                    workbench::recordRecentRemotePath(state, value);
                if (!saveWorkspaceStateCandidate(candidate))
                    return false;
                m_workspaceState = std::move(candidate);
                emit sftpChanged();
                return true;
            });
        QObject::connect(this, &AppController::sftpChanged, pane.get(), &sftp::SftpBrowsePane::placesChanged);
    }
    QObject::connect(pane.get(), &sftp::SftpBrowsePane::finished, pane.get(), [owner = pane.get()] {
        if (owner->state() == sftp::SftpBrowsePane::State::Closed)
            owner->deleteLater();
    });
    if (!pane->open(std::move(request), initialPath))
        return nullptr;
    return pane.release();
}

bool AppController::copySftpPaths(const QStringList &paths, const bool local)
{
    if (paths.isEmpty() || paths.contains(QString{}) || !QGuiApplication::clipboard())
        return false;
    auto display = paths;
    if (local)
        for (auto &path : display)
            path = QDir::toNativeSeparators(path);
    QGuiApplication::clipboard()->setText(display.join(u'\n'));
    return true;
}

bool AppController::insertSftpPath(QObject *source, const QString &directory, const QString &path)
{
    auto *tab = activeTab();
    if (!tab || tab->kind != TerminalTabKind::Ssh || !tab->running || !tab->ssh || !source
        || tab->sftpSession.get() != source || tab->sftpState != QStringLiteral("ready") || tab->sftpPath != directory
        || !tab->inputHistoryBufferReliable)
        return false;

    const auto normalized = sftp::normalizeRemotePath(utf8String(path));
    if (!normalized || *normalized == "/"
        || (sftp::parentRemotePath(*normalized) != utf8String(directory)
            && (!tab->sftpModel || !tab->sftpModel->isVisibleTreeEntry(*normalized))))
        return false;

    const QByteArray &draft = tab->inputHistoryBuffer;
    static constexpr std::string_view plainWordCharacters =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 /._-@%+:=";
    if (!draft.isEmpty() && (!draft.endsWith(' ') || !std::ranges::all_of(draft, [](const char character) {
            return plainWordCharacters.contains(character);
        })))
        return false;
    if (!tab->ssh->queueShellPath(path, tab->semanticObserver))
        return false;
    observeUserInput(*tab, QByteArrayLiteral(" "));
    // Until the worker completes, the new draft and its byte count are unknown.
    tab->inputHistoryBufferReliable = false;
    return true;
}

bool AppController::enqueueSftpWorkspaceRemoteCopy(QObject *source, QObject *target, const QString &path)
{
    auto *from = readyPane(source, this);
    const auto *to = readyPane(target, this);
    if (!from || !to || from == to || !m_transferManager)
        return false;
    const auto sourcePath = sftp::normalizeRemotePath(utf8String(path));
    if (!sourcePath || *sourcePath == "/")
        return false;
    const auto sourceDirectory = utf8String(from->path());
    if (sftp::parentRemotePath(*sourcePath) != sourceDirectory
        && !visibleTreeDescendant(from, sourceDirectory, *sourcePath))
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

bool AppController::enqueueSftpExternalFiles(QObject *target, const QString &directory, const QStringList &urls)
{
    if (auto *local = readyLocalPane(target))
    {
        const QString current = local->path();
        if (!m_transferBatchCoordinator || (directory != current && !directLocalChild(current, directory)))
            return false;
        auto roots = localFileDropRoots(urls);
        if (!roots)
            return false;
        const QString destination = QDir::cleanPath(directory);
        const auto inDestination = [&](const std::string &path) {
            return QFileInfo(QString::fromStdString(path)).absolutePath().compare(destination, Qt::CaseInsensitive)
                   == 0;
        };
        const bool duplicate = std::ranges::all_of(*roots, inDestination);
        if (!duplicate && std::ranges::any_of(*roots, inDestination))
            return false;
        sftp::TransferPlanRequest request{
            .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
            .displayName = utf8String(duplicate ? tr("Duplicate %1 items").arg(urls.size())
                                                : tr("Copy %1 items").arg(urls.size())),
            .destinationRoot = utf8String(destination),
            .sourceRoots = std::move(*roots),
            .direction = sftp::TransferBatchDirection::LocalCopy,
            .duplicateInPlace = duplicate,
        };
        return m_transferBatchCoordinator
            ->enqueue(std::move(request), {}, "utf-8", {}, "utf-8",
                      [pane = QPointer(local), current, destination](const sftp::TransferBatchReceipt &) {
                          if (pane && !pane->busy() && (pane->path() == current || pane->path() == destination))
                              pane->refresh();
                      })
            .has_value();
    }
    if (const auto *pane = readyPane(target, this))
    {
        const auto &endpoint = pane->transferEndpoint();
        return enqueueExternalUpload(m_transferBatchCoordinator.get(), endpoint.profileId, endpoint.requestProvider,
                                     endpoint.filenameEncoding, pane->path(), directory, urls);
    }
    const auto *tab = activeTab();
    if (!tab || tab->kind != TerminalTabKind::Ssh || !target || target != tab->sftpSession.get()
        || tab->sftpState != QStringLiteral("ready"))
        return false;
    return enqueueExternalUpload(m_transferBatchCoordinator.get(), tab->sourceProfileId,
                                 terminalTransferRequestProvider(*tab), tab->sftpFilenameEncoding, tab->sftpPath,
                                 directory, urls);
}

bool AppController::enqueueSftpDuplicate(QObject *target, const QStringList &paths)
{
    if (!target || !m_transferBatchCoordinator || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;

    const auto makeRequest = [&](const std::string &directory, std::vector<std::string> roots,
                                 const std::string &endpoint) {
        const auto count = static_cast<qulonglong>(roots.size());
        return sftp::TransferPlanRequest{
            .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
            .endpointId = endpoint,
            .destinationEndpointId = endpoint,
            .displayName = utf8String(tr("Duplicate %1 items").arg(count)),
            .destinationRoot = directory,
            .sourceRoots = std::move(roots),
            .direction =
                endpoint.empty() ? sftp::TransferBatchDirection::LocalCopy : sftp::TransferBatchDirection::RemoteCopy,
            .duplicateInPlace = true,
        };
    };

    if (const auto *local = readyLocalPane(target))
    {
        std::vector<std::string> roots;
        roots.reserve(static_cast<std::size_t>(paths.size()));
        for (const auto &path : paths)
        {
            if (!directLocalChild(local->path(), path))
                return false;
            roots.push_back(utf8String(QDir::cleanPath(path)));
        }
        return m_transferBatchCoordinator
            ->enqueue(makeRequest(utf8String(local->path()), std::move(roots), {}), {}, "utf-8")
            .has_value();
    }

    QString current;
    QString endpointId;
    QString encoding;
    sftp::TransferRequestProvider provider;
    if (const auto *pane = readyPane(target, this))
    {
        current = pane->path();
        const auto &endpoint = pane->transferEndpoint();
        endpointId = endpoint.profileId;
        encoding = endpoint.filenameEncoding;
        provider = endpoint.requestProvider;
    }
    else if (const auto *tab = activeTab(); tab && tab->kind == TerminalTabKind::Ssh && target == tab->sftpSession.get()
                                            && tab->sftpState == QStringLiteral("ready"))
    {
        current = tab->sftpPath;
        endpointId = tab->sourceProfileId;
        encoding = tab->sftpFilenameEncoding;
        provider = terminalTransferRequestProvider(*tab);
    }
    if (endpointId.isEmpty() || !provider)
        return false;
    const auto rootDirectory = sftp::normalizeRemotePath(utf8String(current));
    if (!rootDirectory)
        return false;
    std::map<std::string, std::vector<std::string>> byFolder;
    for (const auto &path : paths)
    {
        auto source = sftp::normalizeRemotePath(utf8String(path));
        if (!source || *source == "/")
            return false;
        const auto parent = sftp::parentRemotePath(*source);
        if (*rootDirectory != "/" && parent != *rootDirectory && !parent.starts_with(*rootDirectory + '/'))
            return false;
        byFolder[parent].push_back(std::move(*source));
    }
    const auto endpoint = utf8String(endpointId);
    const auto filenameEncoding = utf8String(encoding);
    bool queued = true;
    for (auto &[directory, roots] : byFolder)
    {
        if (!m_transferBatchCoordinator->enqueue(makeRequest(directory, std::move(roots), endpoint), provider,
                                                 filenameEncoding, provider, filenameEncoding))
            queued = false;
    }
    return queued;
}

bool AppController::enqueueSftpWorkspaceBatch(QObject *source, QObject *target, const QString &sourceDirectory,
                                              const QString &destinationDirectory, const QStringList &paths,
                                              const bool preferPacked, const qulonglong moveRequestId)
{
    if (!source || !target || !m_transferBatchCoordinator || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;

    const auto remoteEndpoint = [this](QObject *object) -> std::optional<RemoteWorkspaceEndpoint> {
        if (auto *pane = readyPane(object, this))
            return RemoteWorkspaceEndpoint{.transfer = pane->transferEndpoint(),
                                           .currentDirectory = pane->path(),
                                           .session = pane->previewSession(),
                                           .pane = pane};
        // A sidebar selection can outlive tab focus, but not its exact SFTP worker.
        const auto found = std::ranges::find_if(m_tabs, [object](const auto &tab) {
            return tab->kind == TerminalTabKind::Ssh && object == tab->sftpSession.get()
                   && tab->sftpState == QStringLiteral("ready");
        });
        if (found == m_tabs.end())
            return std::nullopt;
        const auto &tab = **found;
        return RemoteWorkspaceEndpoint{
            .transfer = {.profileId = tab.sourceProfileId,
                         .requestProvider = terminalTransferRequestProvider(tab),
                         .filenameEncoding = tab.sftpFilenameEncoding},
            .currentDirectory = tab.sftpPath,
            .session = tab.sftpSession.get(),
        };
    };
    const auto fromRemote = remoteEndpoint(source);
    const auto toRemote = remoteEndpoint(target);
    auto *fromLocal = readyLocalPane(source);
    const auto *toLocal = readyLocalPane(target);
    if ((!fromRemote && !fromLocal) || (!toRemote && !toLocal))
        return false;
    if (moveRequestId
        && (preferPacked
            || (fromRemote
                && (!fromRemote->session->running() || (toRemote && toRemote->session == fromRemote->session)))))
        return false;
    const auto *origin = fromRemote ? &fromRemote->transfer : nullptr;
    const auto *recipient = toRemote ? &toRemote->transfer : nullptr;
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
        const auto current = utf8String(toRemote->currentDirectory);
        if (!normalized
            || (*normalized != current && sftp::parentRemotePath(*normalized) != current
                && !visibleTreeDescendant(toRemote->pane, current, *normalized, true)))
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
        if (!root || *root == "/")
            return false;
        const auto parent = sftp::parentRemotePath(*root);
        if (parent != remoteSource
            && (!fromRemote || sourceDirectory != fromRemote->currentDirectory
                || !visibleTreeDescendant(fromRemote->pane, remoteSource, *root)))
            return false;
        if (recipient && origin->profileId == recipient->profileId
            && (targetDirectory == parent || targetDirectory == *root || targetDirectory.starts_with(*root + '/')))
            return false;
        roots.push_back(std::move(*root));
    }

    if (fromRemote && fromRemote->pane && fromRemote->pane->directoryModel()->viewMode() == QStringLiteral("tree"))
    {
        const std::set selected(roots.begin(), roots.end());
        std::erase_if(roots, [&selected](const std::string &path) {
            for (auto parent = sftp::parentRemotePath(path); parent != "/"; parent = sftp::parentRemotePath(parent))
                if (selected.contains(parent))
                    return true;
            return false;
        });
    }

    using Direction = sftp::TransferBatchDirection;
    const auto direction = origin ? (recipient ? Direction::RemoteCopy : Direction::Download)
                                  : (recipient ? Direction::Upload : Direction::LocalCopy);
    const auto count = static_cast<qsizetype>(roots.size());
    const QString label = moveRequestId                      ? tr("Move %1 items").arg(count)
                          : direction == Direction::Upload   ? tr("Upload %1 items").arg(count)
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
        .preferPacked = preferPacked && direction == Direction::Download,
    };
    sftp::TransferBatchCompletion completion;
    if (moveRequestId && fromRemote)
    {
        const QPointer<sftp::SftpSession> session(fromRemote->session);
        const auto epoch = session->connectionEpoch();
        completion = [session, epoch, moveRequestId,
                      targetProvider = recipient ? recipient->requestProvider : sftp::TransferRequestProvider{},
                      encoding = recipient ? utf8String(recipient->filenameEncoding)
                                           : std::string("utf-8")](const sftp::TransferBatchReceipt &receipt) {
            if (!session)
                return;
            if (session->connectionEpoch() != epoch)
            {
                emit session->transferredMoveFinished(moveRequestId, {}, {});
                return;
            }
            auto cleanup = std::make_shared<sftp::SftpTransferredMoveRequest>(
                sftp::SftpTransferredMoveRequest{.receipt = receipt,
                                                 .target = targetProvider,
                                                 .targetEncoding = encoding});
            if (!session->finishTransferredMove(std::move(cleanup), moveRequestId))
                emit session->transferredMoveFinished(moveRequestId, {}, {});
        };
    }
    else if (moveRequestId && fromLocal)
    {
        const QPointer<workbench::LocalFileBrowserController> local(fromLocal);
        if (toLocal)
        {
            const QPointer<sftp::TransferBatchCoordinator> coordinator(m_transferBatchCoordinator.get());
            fromLocal->renameMoveEntries(
                paths, localSource, destinationDirectory,
                [local, coordinator, moveRequestId,
                 request = std::move(request)](const sftp::LocalRenameResult &direct) mutable {
                    if (!local)
                        return;
                    if (direct.needsCopy.empty() || !coordinator)
                    {
                        emit local->transferredMoveFinished(moveRequestId, direct.moved, {});
                        return;
                    }
                    request.sourceRoots.clear();
                    for (const auto &path : direct.needsCopy)
                        request.sourceRoots.push_back(utf8String(path));
                    if (!coordinator->enqueue(
                            std::move(request), {}, "utf-8", {}, "utf-8",
                            [local, moveRequestId, moved = direct.moved](const sftp::TransferBatchReceipt &receipt) {
                                if (local)
                                    local->finishTransferredMove(
                                        std::make_shared<sftp::SftpTransferredMoveRequest>(
                                            sftp::SftpTransferredMoveRequest{.receipt = receipt,
                                                                             .completedDirectly = moved}),
                                        moveRequestId);
                            }))
                        emit local->transferredMoveFinished(moveRequestId, direct.moved, {});
                });
            return true;
        }
        completion = [local, moveRequestId, provider = recipient->requestProvider,
                      encoding = utf8String(recipient->filenameEncoding)](const sftp::TransferBatchReceipt &receipt) {
            if (local)
                local->finishTransferredMove(std::make_shared<sftp::SftpTransferredMoveRequest>(
                                                 sftp::SftpTransferredMoveRequest{.receipt = receipt,
                                                                                  .target = provider,
                                                                                  .targetEncoding = encoding}),
                                             moveRequestId);
        };
    }
    if (!primary)
        return m_transferBatchCoordinator->enqueue(std::move(request), {}, "utf-8").has_value();
    if (origin && recipient)
        return m_transferBatchCoordinator
            ->enqueue(std::move(request), origin->requestProvider, utf8String(origin->filenameEncoding),
                      recipient->requestProvider, utf8String(recipient->filenameEncoding), std::move(completion))
            .has_value();
    return m_transferBatchCoordinator
        ->enqueue(std::move(request), primary->requestProvider, utf8String(primary->filenameEncoding), {}, "utf-8",
                  std::move(completion))
        .has_value();
}

} // namespace ztermy
