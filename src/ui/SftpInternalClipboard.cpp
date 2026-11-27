#include "SftpInternalClipboard.h"

#include "application/AppController.h"
#include "application/sftp/SftpSession.h"
#include "application/workbench/LocalFileBrowserController.h"
#include "domain/sftp/TransferBatch.h"
#include "platform/windows/WindowsFileClipboard.h"

namespace ztermy::ui
{
namespace
{
std::vector<std::string> nativePaths(const QStringList &paths)
{
    std::vector<std::string> result;
    result.reserve(static_cast<std::size_t>(paths.size()));
    for (const auto &path : paths)
        result.push_back(path.toStdString());
    return result;
}
} // namespace

SftpInternalClipboard::SftpInternalClipboard(QObject *parent) : QObject(parent) {}

bool SftpInternalClipboard::captureCut(QObject *owner, QObject *session, const QString &directory,
                                       const QStringList &paths)
{
    return capture(owner, session, directory, paths, sftp::FileClipboardOperation::Cut);
}

bool SftpInternalClipboard::captureCopy(QObject *owner, QObject *session, const QString &directory,
                                        const QStringList &paths)
{
    return capture(owner, session, directory, paths, sftp::FileClipboardOperation::Copy);
}

bool SftpInternalClipboard::capture(QObject *owner, QObject *session, const QString &directory,
                                    const QStringList &paths, sftp::FileClipboardOperation operation)
{
    auto *source = qobject_cast<sftp::SftpSession *>(session);
    const auto *local = session == nullptr ? qobject_cast<workbench::LocalFileBrowserController *>(owner) : nullptr;
    if (!owner
        || (local ? local->path() != directory || local->busy() || !local->error().isEmpty()
                  : !source || !source->running())
        || paths.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots)
        || !m_clipboard.capture({.sourceInstance = "active-session",
                                 .directory = directory.toStdString(),
                                 .paths = nativePaths(paths),
                                 .operation = operation}))
        return false;

    disconnect(m_sourceStopped);
    m_source = source;
    m_sourceEpoch = source ? source->connectionEpoch() : 0;
    m_sourceOwner = owner;
    m_sourceIsLocal = local != nullptr;
    m_systemSequence = platform::windowsClipboardSequence();
    if (source)
        m_sourceStopped = connect(source, &sftp::SftpSession::runningChanged, this, [this](bool running) {
            if (!running)
                m_source.clear();
        });
    return true;
}

bool SftpInternalClipboard::sourceAvailable() const
{
    return m_sourceOwner
           && (m_sourceIsLocal || (m_source && m_source->running() && m_source->connectionEpoch() == m_sourceEpoch));
}

QVariantMap SftpInternalClipboard::copySelection() const
{
    const auto selection = m_clipboard.snapshot();
    if (!selection || selection->selection.operation != sftp::FileClipboardOperation::Copy || !sourceAvailable())
        return {};
    QStringList paths;
    for (const auto &path : selection->selection.paths)
        paths.push_back(QString::fromStdString(path));
    return {{QStringLiteral("owner"), QVariant::fromValue(m_sourceOwner.data())},
            {QStringLiteral("directory"), QString::fromStdString(selection->selection.directory)},
            {QStringLiteral("paths"), paths}};
}

QString SftpInternalClipboard::pasteCut(QObject *session, const QString &target, QObject *destinationOwner,
                                        QObject *transferController)
{
    const auto selection = m_clipboard.snapshot();
    if (!selection || m_systemSequence != platform::windowsClipboardSequence())
        return QStringLiteral("native");
    if (!sourceAvailable())
        return QStringLiteral("cut-expired");
    if (selection->selection.operation == sftp::FileClipboardOperation::Copy)
        return QStringLiteral("copy");
    const bool cross = m_sourceIsLocal || m_source.data() != session;
    auto *controller = qobject_cast<AppController *>(transferController);
    if (cross && (!controller || !destinationOwner))
        return QStringLiteral("cut-endpoint");
    if (m_move)
        return QStringLiteral("cut-pending");

    const auto ticket = m_clipboard.beginCut(selection->version);
    if (!ticket)
        return QStringLiteral("cut-pending");
    QStringList paths;
    for (const auto &path : selection->selection.paths)
        paths.push_back(QString::fromStdString(path));
    const auto sourceDirectory = QString::fromStdString(selection->selection.directory);
    const auto request =
        cross ? sftp::SftpSession::nextFileReadRequestId() : m_source->beginMoveEntries(paths, sourceDirectory, target);
    if (!request
        || (cross
            && !controller->enqueueSftpWorkspaceBatch(m_sourceOwner, destinationOwner, sourceDirectory, target, paths,
                                                      false, request)))
    {
        m_clipboard.finishCut(*ticket, {});
        return QStringLiteral("cut-rejected");
    }

    auto *local =
        m_sourceIsLocal ? qobject_cast<workbench::LocalFileBrowserController *>(m_sourceOwner.data()) : nullptr;
    const auto delivered = [this, request, count = paths.size()](quint64 id, const QStringList &moved,
                                                                 const QStringList &recovery) {
        if (id == request)
            finishMove(nullptr, moved, moved.size() == count && recovery.empty(), recovery);
    };
    auto resultConnection =
        local   ? connect(local, &workbench::LocalFileBrowserController::transferredMoveFinished, this, delivered)
        : cross ? connect(m_source.data(), &sftp::SftpSession::transferredMoveFinished, this, delivered)
                : connect(m_source.data(), &sftp::SftpSession::moveEntriesFinished, this,
                          [this, session, request](quint64 id, const QStringList &moved, bool complete) {
                              if (id == request)
                                  finishMove(session, moved, complete);
                          });
    QObject *origin = local ? static_cast<QObject *>(local) : m_source.data();
    m_move.emplace(Move{
        .ticket = *ticket,
        .source = sourceDirectory,
        .target = target,
        .sourceOwner = cross ? m_sourceOwner.data() : nullptr,
        .destinationOwner = cross ? destinationOwner : nullptr,
        .result = std::move(resultConnection),
        .stopped = local ? QMetaObject::Connection{}
                         : connect(
                               m_source.data(), &sftp::SftpSession::runningChanged, this,
                               [this, session](bool running) {
                                   if (!running)
                                       finishMove(session, {}, false);
                               },
                               Qt::QueuedConnection),
        .destroyed = connect(origin, &QObject::destroyed, this,
                             [this] {
                                 finishMove(nullptr, {}, false);
                             }),
    });
    return {};
}

void SftpInternalClipboard::finishMove(QObject *session, const QStringList &moved, bool complete,
                                       const QStringList &recovery)
{
    auto move = std::exchange(m_move, {});
    if (!move)
        return;
    disconnect(move->result);
    disconnect(move->stopped);
    disconnect(move->destroyed);
    m_clipboard.finishCut(move->ticket, nativePaths(moved));
    if (move->sourceOwner)
        emit crossCutFinished(move->sourceOwner, move->source, complete, recovery);
    if (move->destinationOwner)
        emit crossCutFinished(move->destinationOwner, move->target, complete, recovery);
    if (session && !move->sourceOwner && !move->destinationOwner)
        emit cutFinished(session, move->source, move->target, complete);
}
} // namespace ztermy::ui
