#pragma once

#include "platform/windows/WindowsFileClipboard.h"

#include <QFutureWatcher>
#include <QObject>
#include <QVariantList>
#include <QtQmlIntegration/qqmlintegration.h>

namespace ztermy::ui
{
class SftpFileClipboard : public QObject
{
    Q_OBJECT
    QML_ELEMENT

public:
    explicit SftpFileClipboard(QObject *parent = nullptr);
    Q_INVOKABLE bool requestRead();

signals:
    void filesReady(const QVariantList &files, const QString &errorCode);

private:
    QFutureWatcher<platform::FileClipboardResult> m_read;
    bool m_pending = false;
};
} // namespace ztermy::ui
