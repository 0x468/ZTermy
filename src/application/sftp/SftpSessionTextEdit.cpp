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
    QMetaObject::invokeMethod(
        this,
        [this, id = command.id, result = std::move(result)]() mutable {
            if (m_textEditId != id)
                return;
            if (!result || !supportedLineEndings(result->bytes))
            {
                emit textEditFailed(result ? QStringLiteral("unsupported") : editError(result.error()));
                return;
            }
            m_textEdit = std::make_shared<const SftpTextSnapshot>(std::move(*result));
            const auto bytes = QByteArrayView(m_textEdit->bytes);
            QString visible = QString::fromUtf8(bytes.startsWith(utf8Bom) ? bytes.sliced(3) : bytes);
            visible.replace(QStringLiteral("\r\n"), QStringLiteral("\n"));
            emit textEditReady(visible);
        },
        Qt::QueuedConnection);
}

void SftpSession::saveTextOnWorker(SftpClient &client, const SaveTextCommand &command, const std::stop_token &token)
{
    const auto result = saveSftpText(client, *command.original, command.edited, token);
    QMetaObject::invokeMethod(
        this,
        [this, id = command.id, result] {
            if (m_textSaveId == id)
                m_textSaveId = 0;
            if (m_textEditId != id)
                return;
            if (result)
            {
                m_textEdit.reset();
                emit textEditSaved();
            }
            else
                emit textEditFailed(editError(result.error()));
        },
        Qt::QueuedConnection);
}

} // namespace ztermy::sftp
