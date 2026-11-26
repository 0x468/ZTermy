#include "application/sftp/SftpSession.h"

#include <utility>

namespace ztermy::sftp
{
namespace
{
constexpr auto utf8Bom = "\xEF\xBB\xBF";

QString editError(const SftpTextEditError error)
{
    switch (error)
    {
        case SftpTextEditError::Changed:
            return QStringLiteral("changed");
        case SftpTextEditError::InvalidText:
        case SftpTextEditError::UnsupportedFile:
            return QStringLiteral("unsupported");
        case SftpTextEditError::Cancelled:
        case SftpTextEditError::RemoteIo:
            return QStringLiteral("failed");
    }
    return QStringLiteral("failed");
}

bool supportedLineEndings(const QByteArray &bytes)
{
    const auto windowsLines = bytes.count("\r\n");
    return bytes.count('\r') == windowsLines && (windowsLines == 0 || windowsLines == bytes.count('\n'));
}
} // namespace

bool SftpSession::beginTextEdit(const QString &path)
{
    if (!running() || m_textEditId != 0 || m_textSaveId != 0)
        return false;
    m_textEditId = nextFileReadRequestId();
    if (enqueue(LoadTextCommand{.id = m_textEditId, .path = path.toUtf8().toStdString()}) == EnqueueResult::Accepted)
        return true;
    m_textEditId = 0;
    return false;
}

void SftpSession::closeTextEdit()
{
    m_textEditId = 0;
    m_textEdit.reset();
}

bool SftpSession::saveTextEdit(const QString &text)
{
    if (!m_textEdit || !running() || m_textSaveId != 0)
        return false;
    QByteArray edited = text.toUtf8();
    edited.replace("\r\n", "\n");
    if (edited.contains('\r'))
    {
        emit textEditFailed(QStringLiteral("unsupported"));
        return true;
    }
    if (m_textEdit->bytes.contains("\r\n"))
        edited.replace("\n", "\r\n");
    if (m_textEdit->bytes.startsWith(utf8Bom))
        edited.prepend(utf8Bom);
    if (edited.size() > maximumEditableSftpBytes)
    {
        emit textEditFailed(QStringLiteral("too-large"));
        return true;
    }
    if (enqueue(SaveTextCommand{.id = m_textEditId, .original = m_textEdit, .edited = std::move(edited)})
        != EnqueueResult::Accepted)
        return false;
    m_textSaveId = m_textEditId;
    return true;
}

void SftpSession::loadTextOnWorker(SftpClient &client, const LoadTextCommand &command, const std::stop_token &token)
{
    auto result = loadSftpText(client, command.path, token);
    SftpTextSnapshotPtr snapshot;
    QString error;
    if (!result)
        error = editError(result.error());
    else if (!supportedLineEndings(result->bytes))
        error = QStringLiteral("unsupported");
    else
        snapshot = std::make_shared<const SftpTextSnapshot>(std::move(*result));

    if (!QMetaObject::invokeMethod(this, "deliverTextLoad", Qt::QueuedConnection, Q_ARG(quint64, command.id),
                                   Q_ARG(ztermy::sftp::SftpTextSnapshotPtr, snapshot), Q_ARG(QString, error)))
        qWarning("SFTP text-load result could not be queued to its owner thread");
}

void SftpSession::deliverTextLoad(const quint64 id, SftpTextSnapshotPtr snapshot, const QString &error)
{
    if (m_textEditId != id)
        return;
    if (!snapshot)
    {
        emit textEditFailed(error);
        return;
    }
    m_textEdit = std::move(snapshot);
    const auto bytes = QByteArrayView(m_textEdit->bytes);
    QString visible = QString::fromUtf8(bytes.startsWith(utf8Bom) ? bytes.sliced(3) : bytes);
    visible.replace(QStringLiteral("\r\n"), QStringLiteral("\n"));
    emit textEditReady(visible);
}

void SftpSession::saveTextOnWorker(SftpClient &client, const SaveTextCommand &command, const std::stop_token &token)
{
    const auto result = saveSftpText(client, *command.original, command.edited, token);
    const QString error = result ? QString{} : editError(result.error());
    if (!QMetaObject::invokeMethod(this, "deliverTextSave", Qt::QueuedConnection, Q_ARG(quint64, command.id),
                                   Q_ARG(QString, error)))
        qWarning("SFTP text-save result could not be queued to its owner thread");
}

void SftpSession::deliverTextSave(const quint64 id, const QString &error)
{
    if (m_textSaveId == id)
        m_textSaveId = 0;
    if (m_textEditId != id)
        return;
    if (error.isEmpty())
    {
        m_textEdit.reset();
        emit textEditSaved();
    }
    else
        emit textEditFailed(error);
}

} // namespace ztermy::sftp
