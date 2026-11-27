#pragma once

#include "application/sftp/SftpDirectoryModel.h"
#include "application/sftp/TransferManager.h"

#include <functional>

namespace ztermy::sftp
{

// One endpoint, one model, one worker. The owner may keep a closing pane alive
// until finished; switching tabs does not move the worker to another endpoint.
class SftpBrowsePane final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(SftpDirectoryModel *directoryModel READ directoryModel CONSTANT)
    Q_PROPERTY(QObject *previewSession READ previewSession CONSTANT)
    Q_PROPERTY(QString path READ path NOTIFY changed)
    Q_PROPERTY(QString homePath READ homePath NOTIFY changed)
    Q_PROPERTY(State state READ state NOTIFY changed)
    Q_PROPERTY(QString status READ status NOTIFY changed)
    Q_PROPERTY(QString filenameEncoding READ filenameEncoding CONSTANT)
    Q_PROPERTY(bool mutationPending READ mutationPending NOTIFY changed)
    Q_PROPERTY(bool mutationFailed READ mutationFailed NOTIFY changed)
    Q_PROPERTY(bool placesAvailable READ placesAvailable CONSTANT)
    Q_PROPERTY(QStringList bookmarkedPaths READ bookmarkedPaths NOTIFY placesChanged)
    Q_PROPERTY(QStringList recentPaths READ recentPaths NOTIFY placesChanged)

public:
    struct TransferEndpoint final
    {
        QString profileId;
        TransferRequestProvider requestProvider;
        QString filenameEncoding = QStringLiteral("utf-8");
    };

    enum class State : std::uint8_t
    {
        Idle,
        Connecting,
        Loading,
        Ready,
        DirectoryError,
        ConnectionError,
        Closed,
    };
    Q_ENUM(State)

    explicit SftpBrowsePane(SftpClientFactory factory = {}, QObject *parent = nullptr);
    [[nodiscard]] bool open(ssh::SshConnectionRequest request, const QString &initialPath = {});
    [[nodiscard]] SftpDirectoryModel *directoryModel() noexcept;
    [[nodiscard]] SftpSession *previewSession() noexcept { return &m_session; }
    [[nodiscard]] QString path() const;
    [[nodiscard]] QString homePath() const;
    [[nodiscard]] State state() const noexcept;
    [[nodiscard]] QString status() const;
    [[nodiscard]] bool workerFinished() const noexcept;
    [[nodiscard]] bool mutationPending() const noexcept;
    [[nodiscard]] bool mutationFailed() const noexcept;
    void bindTransferEndpoint(TransferEndpoint endpoint);
    [[nodiscard]] const TransferEndpoint &transferEndpoint() const noexcept;
    [[nodiscard]] QString filenameEncoding() const { return m_transferEndpoint.filenameEncoding; }
    void bindPlaces(std::function<QStringList(bool bookmarks)> read,
                    std::function<bool(const QString &path, bool toggleBookmark)> write);
    [[nodiscard]] bool placesAvailable() const noexcept;
    [[nodiscard]] QStringList bookmarkedPaths() const;
    [[nodiscard]] QStringList recentPaths() const;

    Q_INVOKABLE void navigate(const QString &path);
    Q_INVOKABLE bool toggleCurrentBookmark();
    Q_INVOKABLE bool createEntry(const QString &name, bool directory);
    Q_INVOKABLE bool renameEntry(const QString &path, const QString &newName);
    Q_INVOKABLE bool removeEntry(const QString &path, bool directory);
    Q_INVOKABLE bool removeSelection(const QString &directory, const QStringList &paths);
    Q_INVOKABLE bool setEntryMode(const QString &path, int mode);
    Q_INVOKABLE bool moveEntriesToParent(const QStringList &paths, const QString &anchorPath);
    Q_INVOKABLE bool moveEntriesToDirectory(const QStringList &paths, const QString &sourceDirectory,
                                            const QString &targetDirectory);
    Q_INVOKABLE void confirmHostKey(bool remember);
    Q_INVOKABLE void rejectHostKey();
    Q_INVOKABLE void close();

signals:
    void changed();
    void placesChanged();
    void finished();
    void hostKeyConfirmationRequired(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void hostKeyChanged(const QString &endpoint, const QString &algorithm, const QString &fingerprint);

private:
    void requestDirectory(const QString &path, int historyStep = 0);
    void setState(State state);
    void finishMutation(bool succeeded, bool refreshOnFailure = false);
    [[nodiscard]] std::optional<std::string> operationEntry(const QString &path) const;

    SftpDirectoryModel m_model;
    SftpSession m_session;
    TransferEndpoint m_transferEndpoint;
    std::function<QStringList(bool)> m_readPlaces;
    std::function<bool(const QString &, bool)> m_writePlace;
    QString m_initialPath;
    QString m_homePath;
    QString m_path;
    quint64 m_generation = 0;
    quint64 m_treeRequest = 0;
    QString m_mutationDirectory;
    bool m_mutationFailed = false;
    State m_state = State::Idle;
};

} // namespace ztermy::sftp
