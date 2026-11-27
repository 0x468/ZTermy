#include "application/sftp/SftpBrowsePane.h"

#include <QCoreApplication>
#include <QMetaEnum>

#include <algorithm>
#include <utility>

namespace ztermy::sftp
{

SftpBrowsePane::SftpBrowsePane(SftpClientFactory factory, QObject *parent)
    : QObject(parent), m_session(std::move(factory))
{
    connect(&m_session, &SftpSession::workerFinishedChanged, this, &SftpBrowsePane::finished);
    connect(&m_session, &SftpSession::hostKeyConfirmationRequired, this, &SftpBrowsePane::hostKeyConfirmationRequired);
    connect(&m_session, &SftpSession::hostKeyChanged, this, &SftpBrowsePane::hostKeyChanged);
    connect(&m_session, &SftpSession::connectionFailed, this, [this] {
        setState(State::ConnectionError);
    });
    connect(&m_session, &SftpSession::homeDirectoryReady, this, [this](const QString &path) {
        m_homePath = path;
        requestDirectory(m_initialPath.isEmpty() ? m_homePath : m_initialPath);
    });
    connect(&m_session, &SftpSession::directoryReady, this,
            [this](quint64, const quint64 generation, const QString &path, const DirectoryListingPtr &entries) {
                if (generation != m_generation)
                    return;
                const bool visited = m_path != path;
                m_path = path;
                m_model.setEntries(entries, path, !visited);
                m_model.acceptDirectoryVisit(path);
                setState(State::Ready);
                if (visited && m_writePlace)
                    (void)m_writePlace(path, false);
            });
    connect(&m_session, &SftpSession::operationFailed, this,
            [this](const quint64 request, const SftpOperationKind operation) {
                if (operation == SftpOperationKind::ListDirectory && request == m_generation)
                    setState(State::DirectoryError);
                else if (operation != SftpOperationKind::ListDirectory)
                    finishMutation(false, operation == SftpOperationKind::MoveEntries
                                              || operation == SftpOperationKind::RemoveDirectory);
            });
    connect(&m_session, &SftpSession::operationSucceeded, this, [this] {
        finishMutation(true);
    });
    connect(&m_model, &SftpDirectoryModel::historyNavigationRequested, this, [this](const int step) {
        if (m_state != State::Ready && m_state != State::DirectoryError)
            return;
        const QString target = m_model.historyTarget(step);
        if (!target.isEmpty())
            requestDirectory(target, step);
    });
    connect(&m_model, &SftpDirectoryModel::treeDirectoryRequested, this, [this](const QString &path) {
        m_session.requestTreeDirectory(++m_treeRequest, m_generation, path);
    });
    connect(&m_session, &SftpSession::treeDirectoryReady, this,
            [this](quint64, const quint64 generation, const QString &path, const DirectoryListingPtr &entries) {
                if (generation == m_generation)
                    m_model.applyTreeEntries(path, entries);
            });
    connect(&m_session, &SftpSession::treeDirectoryFailed, this,
            [this](quint64, const quint64 generation, const QString &path) {
                if (generation == m_generation)
                    m_model.applyTreeError(path,
                                           QCoreApplication::translate("ztermy::AppController",
                                                                       "The remote directory could not be loaded."));
            });
}

bool SftpBrowsePane::open(ssh::SshConnectionRequest request, const QString &initialPath)
{
    if (m_state != State::Idle)
        return false;
    m_initialPath = initialPath;
    m_session.setFilenameEncoding(m_transferEndpoint.filenameEncoding);
    if (m_session.start(std::move(request)))
    {
        setState(State::ConnectionError);
        return false;
    }
    setState(State::Connecting);
    return true;
}

SftpDirectoryModel *SftpBrowsePane::directoryModel() noexcept
{
    return &m_model;
}
QString SftpBrowsePane::path() const
{
    return m_path;
}
QString SftpBrowsePane::homePath() const
{
    return m_homePath;
}
SftpBrowsePane::State SftpBrowsePane::state() const noexcept
{
    return m_state;
}
QString SftpBrowsePane::status() const
{
    return QString::fromLatin1(QMetaEnum::fromType<State>().valueToKey(static_cast<int>(m_state)));
}
bool SftpBrowsePane::workerFinished() const noexcept
{
    return m_session.workerFinished();
}

bool SftpBrowsePane::mutationPending() const noexcept
{
    return !m_mutationDirectory.isEmpty();
}

bool SftpBrowsePane::mutationFailed() const noexcept
{
    return m_mutationFailed;
}

void SftpBrowsePane::bindTransferEndpoint(TransferEndpoint endpoint)
{
    Q_ASSERT(m_state == State::Idle);
    m_transferEndpoint = std::move(endpoint);
}

const SftpBrowsePane::TransferEndpoint &SftpBrowsePane::transferEndpoint() const noexcept
{
    return m_transferEndpoint;
}

void SftpBrowsePane::bindPlaces(std::function<QStringList(bool)> read, std::function<bool(const QString &, bool)> write)
{
    Q_ASSERT(m_state == State::Idle);
    m_readPlaces = std::move(read);
    m_writePlace = std::move(write);
}

bool SftpBrowsePane::placesAvailable() const noexcept
{
    return static_cast<bool>(m_readPlaces);
}

QStringList SftpBrowsePane::bookmarkedPaths() const
{
    return m_readPlaces ? m_readPlaces(true) : QStringList{};
}

QStringList SftpBrowsePane::recentPaths() const
{
    return m_readPlaces ? m_readPlaces(false) : QStringList{};
}

bool SftpBrowsePane::toggleCurrentBookmark()
{
    return m_state == State::Ready && !m_path.isEmpty() && m_writePlace && m_writePlace(m_path, true);
}

void SftpBrowsePane::navigate(const QString &path)
{
    if (m_state == State::Ready || m_state == State::Loading || m_state == State::DirectoryError)
        requestDirectory(path);
}

bool SftpBrowsePane::createEntry(const QString &name, const bool directory)
{
    if (m_state != State::Ready || mutationPending())
        return false;
    const auto location = joinRemotePath(m_path.toUtf8().toStdString(), name.toUtf8().toStdString());
    if (!location)
        return false;

    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    const QString target = QString::fromStdString(*location);
    if (directory)
        m_session.requestCreateDirectory(0, target);
    else
        m_session.requestCreateFile(0, target);
    emit changed();
    return true;
}

bool SftpBrowsePane::renameEntry(const QString &path, const QString &newName)
{
    if (m_state != State::Ready || mutationPending())
        return false;
    const auto source = operationEntry(path);
    if (!source)
        return false;
    const auto replacement = joinRemotePath(parentRemotePath(*source), newName.toUtf8().toStdString());
    if (!replacement || *replacement == *source)
        return false;

    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    m_session.requestRenameEntry(0, QString::fromStdString(*source), QString::fromStdString(*replacement));
    emit changed();
    return true;
}

std::optional<std::string> SftpBrowsePane::operationEntry(const QString &path) const
{
    auto target = normalizeRemotePath(path.toUtf8().toStdString());
    if (!target || *target == "/")
        return std::nullopt;
    const auto root = m_path.toUtf8().toStdString();
    const auto prefix = root == "/" ? root : root + '/';
    if (parentRemotePath(*target) != root && (!target->starts_with(prefix) || !m_model.isVisibleTreeEntry(*target)))
        return std::nullopt;
    return std::move(*target);
}

bool SftpBrowsePane::removeEntry(const QString &path, const bool directory)
{
    if (m_state != State::Ready || mutationPending())
        return false;
    const auto target = operationEntry(path);
    if (!target)
        return false;
    if (directory)
        return removeSelection(m_path, {QString::fromStdString(*target)});
    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    m_session.requestRemoveEntry(0, QString::fromStdString(*target), false);
    emit changed();
    return true;
}

bool SftpBrowsePane::removeSelection(const QString &directory, const QStringList &paths)
{
    if (m_state != State::Ready || mutationPending() || directory != m_path
        || !m_session.beginRemoveSelection(directory, paths))
        return false;
    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    emit changed();
    return true;
}

bool SftpBrowsePane::setEntryMode(const QString &path, const int mode)
{
    if (m_state != State::Ready || mutationPending())
        return false;
    const auto target = operationEntry(path);
    if (!target || !m_session.setEntryMode(QString::fromStdString(*target), mode))
        return false;
    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    emit changed();
    return true;
}

bool SftpBrowsePane::moveEntriesToParent(const QStringList &paths, const QString &anchorPath)
{
    if (m_state != State::Ready || mutationPending())
        return false;
    const auto anchor = operationEntry(anchorPath);
    if (!anchor)
        return false;
    const auto directory = parentRemotePath(*anchor);
    if (!std::ranges::all_of(paths,
                             [this, &directory](const QString &path) {
                                 const auto entry = operationEntry(path);
                                 return entry && parentRemotePath(*entry) == directory;
                             })
        || !m_session.moveEntriesToParent(paths, anchorPath))
    {
        m_mutationFailed = true;
        emit changed();
        return false;
    }
    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    emit changed();
    return true;
}

bool SftpBrowsePane::moveEntriesToDirectory(const QStringList &paths, const QString &sourceDirectory,
                                            const QString &targetDirectory)
{
    if (m_state != State::Ready || mutationPending())
        return false;
    const auto directory = sourceDirectory.toUtf8().toStdString();
    if (!std::ranges::all_of(paths,
                             [this, &directory](const QString &path) {
                                 const auto entry = operationEntry(path);
                                 return entry && parentRemotePath(*entry) == directory;
                             })
        || m_session.beginMoveEntries(paths, sourceDirectory, targetDirectory) == 0)
        return false;
    m_mutationDirectory = m_path;
    m_mutationFailed = false;
    emit changed();
    return true;
}

void SftpBrowsePane::finishMutation(const bool succeeded, const bool refreshOnFailure)
{
    if (!mutationPending())
        return;
    const auto directory = std::exchange(m_mutationDirectory, {});
    m_mutationFailed = !succeeded;
    if ((succeeded || refreshOnFailure) && m_state == State::Ready && m_path == directory)
        requestDirectory(m_path);
    else
        emit changed();
}

void SftpBrowsePane::confirmHostKey(const bool remember)
{
    m_session.confirmHostKey(remember);
}
void SftpBrowsePane::rejectHostKey()
{
    m_session.rejectHostKey();
}

void SftpBrowsePane::close()
{
    if (m_state == State::Closed)
        return;
    disconnect(&m_session, nullptr, this, nullptr);
    const bool finishedBeforeClose = workerFinished();
    if (!finishedBeforeClose)
    {
        connect(&m_session, &SftpSession::workerFinishedChanged, this, &SftpBrowsePane::finished);
        m_session.requestStop();
    }
    setState(State::Closed);
    if (finishedBeforeClose)
        emit finished();
}

void SftpBrowsePane::requestDirectory(const QString &path, const int historyStep)
{
    m_model.beginDirectoryRequest(historyStep);
    const quint64 generation = ++m_generation;
    m_session.requestDirectory(generation, generation, path);
    setState(State::Loading);
}

void SftpBrowsePane::setState(const State state)
{
    m_state = state;
    emit changed();
}

} // namespace ztermy::sftp
