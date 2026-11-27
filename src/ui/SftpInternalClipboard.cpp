#include "SftpInternalClipboard.h"

#include "application/sftp/SftpSession.h"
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

bool SftpInternalClipboard::captureCut(QObject *session, const QString &directory, const QStringList &paths)
{
    auto *source = qobject_cast<sftp::SftpSession *>(session);
    if (!source || !source->running()
        || !m_clipboard.capture({.sourceInstance = "active-session",
                                 .directory = directory.toStdString(),
                                 .paths = nativePaths(paths),
                                 .operation = sftp::FileClipboardOperation::Cut}))
        return false;

    disconnect(m_sourceStopped);
    m_source = source;
    m_systemSequence = platform::windowsClipboardSequence();
    m_sourceStopped = connect(source, &sftp::SftpSession::runningChanged, this, [this](bool running) {
        if (!running)
            m_source.clear();
    });
    return true;
}

QString SftpInternalClipboard::pasteCut(QObject *session, const QString &target)
{
    const auto selection = m_clipboard.snapshot();
    if (!selection || m_systemSequence != platform::windowsClipboardSequence())
        return QStringLiteral("native");
    if (!m_source || !m_source->running())
        return QStringLiteral("cut-expired");
    if (m_source.data() != session)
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
    const auto request = m_source->beginMoveEntries(paths, sourceDirectory, target);
    if (!request)
    {
        m_clipboard.finishCut(*ticket, {});
        return QStringLiteral("cut-rejected");
    }

    m_move.emplace(Move{
        .ticket = *ticket,
        .source = sourceDirectory,
        .target = target,
        .result = connect(m_source.data(), &sftp::SftpSession::moveEntriesFinished, this,
                          [this, session, request](quint64 id, const QStringList &moved, bool complete) {
                              if (id == request)
                                  finishMove(session, moved, complete);
                          }),
        .stopped = connect(m_source.data(), &sftp::SftpSession::runningChanged, this,
                           [this, session](bool running) {
                               if (!running)
                                   finishMove(session, {}, false);
                           }),
        .destroyed = connect(m_source.data(), &QObject::destroyed, this,
                             [this] {
                                 finishMove(nullptr, {}, false);
                             }),
    });
    return {};
}

void SftpInternalClipboard::finishMove(QObject *session, const QStringList &moved, bool complete)
{
    auto move = std::exchange(m_move, {});
    if (!move)
        return;
    disconnect(move->result);
    disconnect(move->stopped);
    disconnect(move->destroyed);
    m_clipboard.finishCut(move->ticket, nativePaths(moved));
    emit cutFinished(session, move->source, move->target, complete);
}
} // namespace ztermy::ui
