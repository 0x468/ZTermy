#pragma once

#include <QObject>
#include <QPointer>
#include <QSettings>
#include <QStringList>
#include <QThreadPool>
#include <QVariantList>
#include <functional>
#include <memory>
#include <stop_token>

namespace ztermy::sftp
{
struct SftpTransferredMoveRequest;
struct LocalRenameResult;
} // namespace ztermy::sftp

namespace ztermy::workbench
{

class LocalDirectoryPlaces final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QStringList bookmarkedPaths READ bookmarkedPaths NOTIFY changed)
    Q_PROPERTY(QStringList recentPaths READ recentPaths NOTIFY changed)

public:
    explicit LocalDirectoryPlaces(const QString &settingsPath, QObject *parent = nullptr);
    [[nodiscard]] QStringList bookmarkedPaths() const;
    [[nodiscard]] QStringList recentPaths() const;
    void toggleBookmark(const QString &path);
    void recordVisit(const QString &path);

signals:
    void changed();

private:
    QSettings m_settings;
};

class LocalFileBrowserController final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QString path READ path NOTIFY changed)
    Q_PROPERTY(QVariantList entries READ entries NOTIFY changed)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)
    Q_PROPERTY(QString error READ error NOTIFY changed)
    Q_PROPERTY(bool mutationPending READ mutationPending NOTIFY changed)
    Q_PROPERTY(bool canGoBack READ canGoBack NOTIFY changed)
    Q_PROPERTY(bool canGoForward READ canGoForward NOTIFY changed)
    Q_PROPERTY(ztermy::workbench::LocalDirectoryPlaces *places READ places CONSTANT)

public:
    explicit LocalFileBrowserController(QObject *parent = nullptr);
    ~LocalFileBrowserController() override;

    [[nodiscard]] QString path() const;
    [[nodiscard]] QVariantList entries() const;
    [[nodiscard]] bool busy() const noexcept;
    [[nodiscard]] QString error() const;
    [[nodiscard]] bool mutationPending() const noexcept;
    [[nodiscard]] bool canGoBack() const noexcept;
    [[nodiscard]] bool canGoForward() const noexcept;
    [[nodiscard]] LocalDirectoryPlaces *places() const noexcept;
    void bindPlaces(LocalDirectoryPlaces *places);
    void finishTransferredMove(std::shared_ptr<const sftp::SftpTransferredMoveRequest> request, quint64 id);
    void renameMoveEntries(QStringList paths, QString source, QString target,
                           std::function<void(const sftp::LocalRenameResult &)> completed);

    Q_INVOKABLE void navigate(const QString &pathOrUrl);
    Q_INVOKABLE void navigateUp();
    Q_INVOKABLE void goBack();
    Q_INVOKABLE void goForward();
    Q_INVOKABLE void goHome();
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void toggleCurrentBookmark();
    Q_INVOKABLE bool openPath(const QString &pathOrUrl);
    Q_INVOKABLE bool createEntry(const QString &directory, const QString &name, bool folder);
    Q_INVOKABLE bool renameEntry(const QString &directory, const QString &path, const QString &name);
    Q_INVOKABLE bool trashEntries(const QString &directory, const QStringList &paths);
    Q_INVOKABLE quint64 beginExtraction(const QString &pathOrUrl, const QString &folderName);
    Q_INVOKABLE void cancelArchive(quint64 requestId);

signals:
    void changed();
    void archiveFinished(quint64 requestId, const QString &reason);
    void mutationFinished(const QString &directory, const QString &reason);
    void transferredMoveFinished(quint64 requestId, const QStringList &movedSources, const QStringList &recoveryPaths);

private:
    Q_SIGNAL void listingReady(quint64 generation, QString path, QVariantList entries, QString error);
    Q_SIGNAL void extractionReady(quint64 requestId, const QString &reason);
    void applyListing(quint64 generation, QString path, QVariantList entries, const QString &error);
    void requestListing(QString path, qsizetype historyIndex = -1);
    void finishExtraction(quint64 requestId, const QString &reason);
    bool queueMutation(const QString &directory, std::function<QString(const std::stop_token &)> operation);

    QString m_path;
    QPointer<LocalDirectoryPlaces> m_places;
    QStringList m_history;
    qsizetype m_historyIndex = -1;
    qsizetype m_requestedHistoryIndex = -1;
    QVariantList m_entries;
    QString m_error;
    QThreadPool m_worker;
    quint64 m_generation = 0;
    quint64 m_nextExtractionId = 0;
    quint64 m_extractionId = 0;
    std::stop_source m_extractionCancellation{std::nostopstate};
    std::stop_source m_moveCancellation;
    bool m_busy = false;
    bool m_mutationPending = false;
};

} // namespace ztermy::workbench
