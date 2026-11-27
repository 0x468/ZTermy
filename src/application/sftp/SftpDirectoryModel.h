#pragma once

#include "application/sftp/SftpSession.h"

#include <QAbstractListModel>
#include <QString>
#include <QStringList>
#include <QVariantMap>

#include <cstdint>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace ztermy::sftp
{

class SftpDirectoryModel final : public QAbstractListModel
{
    Q_OBJECT
    Q_PROPERTY(bool showHidden READ showHidden WRITE setShowHidden NOTIFY showHiddenChanged)
    Q_PROPERTY(QString filterText READ filterText WRITE setFilterText NOTIFY filterTextChanged)
    Q_PROPERTY(int selectedCount READ selectedCount NOTIFY selectionChanged)
    Q_PROPERTY(QString viewMode READ viewMode WRITE setViewMode NOTIFY viewModeChanged)
    Q_PROPERTY(QString sortColumn READ sortColumn WRITE setSortColumn NOTIFY sortChanged)
    Q_PROPERTY(bool sortAscending READ sortAscending WRITE setSortAscending NOTIFY sortChanged)
    Q_PROPERTY(bool directoriesFirst READ directoriesFirst WRITE setDirectoriesFirst NOTIFY sortChanged)
    Q_PROPERTY(bool canGoBack READ canGoBack NOTIFY navigationHistoryChanged)
    Q_PROPERTY(bool canGoForward READ canGoForward NOTIFY navigationHistoryChanged)

public:
    enum Role : std::uint16_t
    {
        NameRole = Qt::UserRole + 1,
        RemotePathRole,
        TypeRole,
        SizeRole,
        ModifiedUtcSecondsRole,
        PermissionsRole,
        HiddenRole,
        SelectedRole,
        DepthRole,
        ExpandedRole,
        ExpandableRole,
        LoadingRole,
        LoadErrorRole,
        OwnerIdRole,
        GroupIdRole,
    };

    explicit SftpDirectoryModel(QObject *parent = nullptr);

    [[nodiscard]] int rowCount(const QModelIndex &parent = {}) const override;
    [[nodiscard]] QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override;
    [[nodiscard]] QHash<int, QByteArray> roleNames() const override;

    [[nodiscard]] bool showHidden() const noexcept;
    void setShowHidden(bool show);
    [[nodiscard]] QString filterText() const;
    void setFilterText(const QString &text);
    [[nodiscard]] int selectedCount() const noexcept;
    [[nodiscard]] QString viewMode() const;
    [[nodiscard]] bool isVisibleTreeEntry(std::string_view remotePath, bool directoryOnly = false) const;
    void setViewMode(const QString &mode);
    [[nodiscard]] QString sortColumn() const;
    void setSortColumn(const QString &column);
    [[nodiscard]] bool sortAscending() const noexcept;
    void setSortAscending(bool ascending);
    [[nodiscard]] bool directoriesFirst() const noexcept;
    void setDirectoriesFirst(bool enabled);

    void setEntries(const DirectoryListingPtr &entries, const QString &remotePath = {}, bool preserveExpanded = false);
    [[nodiscard]] bool canGoBack() const noexcept;
    [[nodiscard]] bool canGoForward() const noexcept;
    [[nodiscard]] QString historyTarget(int step) const;
    void beginDirectoryRequest(int historyStep = 0);
    void acceptDirectoryVisit(const QString &path);
    Q_INVOKABLE void goBack();
    Q_INVOKABLE void goForward();
    [[nodiscard]] Q_INVOKABLE QVariantMap entry(int row) const;
    [[nodiscard]] Q_INVOKABLE QStringList visibleDirectoryPaths() const;
    Q_INVOKABLE bool setSelected(int row, bool selected);
    Q_INVOKABLE void selectRange(int firstRow, int lastRow, bool clearExisting = true);
    Q_INVOKABLE void clearSelection();
    [[nodiscard]] Q_INVOKABLE QStringList selectedPaths() const;
    Q_INVOKABLE bool toggleExpanded(int row);
    void applyTreeEntries(const QString &remotePath, const DirectoryListingPtr &entries);
    void applyTreeError(const QString &remotePath, const QString &message);

signals:
    void showHiddenChanged();
    void filterTextChanged();
    void selectionChanged();
    void viewModeChanged();
    void sortChanged();
    void treeDirectoryRequested(const QString &remotePath);
    void navigationHistoryChanged();
    void historyNavigationRequested(int step);

private:
    void rebuildVisibleRows();
    void restoreExpandedRows();
    [[nodiscard]] const DirectoryEntry *visibleEntry(int row) const noexcept;
    void appendTreeRows(const DirectoryListing &entries, int depth, std::unordered_set<std::string> &ancestors);
    void sortEntries(DirectoryListing &entries) const;
    [[nodiscard]] bool matchesFilter(const DirectoryEntry &entry) const;
    [[nodiscard]] static QString qString(std::string_view text);
    [[nodiscard]] static QString typeName(EntryType type);

    DirectoryListing m_entries;
    std::vector<std::size_t> m_visibleRows;
    struct TreeState final
    {
        DirectoryListing children;
        QString error;
        bool loaded = false;
        bool expanded = false;
        bool loading = false;
    };
    struct TreeRow final
    {
        DirectoryEntry entry;
        QString error;
        int depth = 0;
        bool expanded = false;
        bool loading = false;
    };
    std::unordered_map<std::string, TreeState> m_treeStates;
    std::vector<TreeRow> m_treeRows;
    std::unordered_set<std::string> m_restoreExpanded;
    std::unordered_set<std::string> m_selectedPaths;
    QString m_filterText;
    QStringList m_navigationHistory;
    qsizetype m_historyIndex = -1;
    qsizetype m_requestedHistoryIndex = -1;
    QString m_sortColumn = QStringLiteral("name");
    bool m_treeMode = false;
    bool m_showHidden = false;
    bool m_sortAscending = true;
    bool m_directoriesFirst = true;
};

} // namespace ztermy::sftp
