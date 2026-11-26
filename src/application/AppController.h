#pragma once
#include "application/AppControllerResultTypes.h"
#include "application/actions/ActionRegistry.h"
#include "application/ai/AiActionToolDispatcher.h"
#include "application/ai/AiActivityModel.h"
#include "application/ai/AiConversationHistoryModel.h"
#include "application/ai/AiConversationModel.h"
#include "application/ai/AiReadToolDispatcher.h"
#include "application/ai/AiSecretStore.h"
#include "application/ai/AiTurnRunner.h"
#include "application/ai/McpRuntimeManager.h"
#include "application/forwarding/PortForwardingJob.h"
#include "application/logging/ConnectionHistoryController.h"
#include "application/security/CredentialVaultCoordinator.h"
#include "application/sftp/SftpDirectoryModel.h"
#include "application/sftp/TransferBatchCoordinator.h"
#include "application/sftp/TransferManager.h"
#include "application/ssh/SshTerminalSession.h"
#include "application/terminal/LocalTerminalSession.h"
#include "application/terminal/TerminalSessionState.h"
#include "application/terminal/WindowsLocalShellCatalog.h"
#include "core/config/ApplicationLaunchRequest.h"
#include "core/config/ApplicationPaths.h"
#include "core/config/ApplicationSettings.h"
#include "core/config/TerminalThemeCatalog.h"
#include "domain/ai/AiCommandTracker.h"
#include "domain/ai/AiContextBroker.h"
#include "domain/ai/AiToolDispatchLedger.h"
#include "domain/workbench/TerminalWorkspaceTransfer.h"
#include "infrastructure/ai/AiPermissionRuleStore.h"
#include "infrastructure/ai/AiQuickMessageStore.h"
#include "infrastructure/ai/AiUserSkillCatalog.h"
#include "infrastructure/ai/OpenAiSubscriptionAuthSession.h"
#include "infrastructure/ai/OpenAiSubscriptionTokenRefresher.h"
#include "infrastructure/ai/OpenAiSubscriptionUsage.h"
#include "infrastructure/ai/ProviderModelCatalog.h"
#include "infrastructure/forwarding/PortForwardingRuleStore.h"
#include "infrastructure/logging/SessionLogWriter.h"
#include "infrastructure/ssh/SshKeychainStore.h"
#include "infrastructure/ssh/SshProfileStore.h"
#include "infrastructure/workbench/PowerShellHistoryReader.h"
#include "infrastructure/workbench/ScriptStore.h"
#include "infrastructure/workbench/WorkspaceStateStore.h"

#include <QHash>
#include <QJsonObject>
#include <QMetaType>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QString>
#include <QStringList>
#include <QThreadPool>
#include <QTimer>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <cstddef>
#include <cstdint>
#include <deque>
#include <expected>
#include <functional>
#include <memory>
#include <optional>
#include <string_view>
#include <vector>

namespace ztermy::ui
{
class TerminalItem;
}

namespace ztermy::windowing
{
class WindowsProtectedClipboard;
}

namespace ztermy::ssh
{
class KeychainController;
class KnownHostsController;
} // namespace ztermy::ssh

namespace ztermy
{

class AppController final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool sshActive READ sshActive NOTIFY sshActiveChanged)
    Q_PROPERTY(QString startupRecoveryNotice READ startupRecoveryNotice NOTIFY startupRecoveryNoticeChanged)
    Q_PROPERTY(QString workspaceOperationMessage READ workspaceOperationMessage NOTIFY workspaceOperationChanged)
    Q_PROPERTY(bool hostKeyPromptVisible READ hostKeyPromptVisible NOTIFY hostKeyPromptChanged)
    Q_PROPERTY(QString hostKeyEndpoint READ hostKeyEndpoint NOTIFY hostKeyPromptChanged)
    Q_PROPERTY(QString hostKeyAlgorithm READ hostKeyAlgorithm NOTIFY hostKeyPromptChanged)
    Q_PROPERTY(QString hostKeyFingerprint READ hostKeyFingerprint NOTIFY hostKeyPromptChanged)
    Q_PROPERTY(bool hostKeyChangedWarning READ hostKeyChangedWarning NOTIFY hostKeyPromptChanged)
    Q_PROPERTY(QString defaultPrivateKeyPath READ defaultPrivateKeyPath CONSTANT)
    Q_PROPERTY(QVariantList hostProfiles READ hostProfiles NOTIFY hostProfilesChanged)
    Q_PROPERTY(QVariantList recentHostProfiles READ recentHostProfiles NOTIFY hostProfilesChanged)
    Q_PROPERTY(QStringList hostProfileGroups READ hostProfileGroups NOTIFY hostProfilesChanged)
    Q_PROPERTY(QStringList collapsedHostSections READ collapsedHostSections NOTIFY hostWorkspaceChanged)
    Q_PROPERTY(QVariantList terminalTabs READ terminalTabs NOTIFY terminalTabsChanged)
    Q_PROPERTY(QVariantList sftpTerminalSources READ sftpTerminalSources NOTIFY terminalTabsChanged)
    Q_PROPERTY(bool canReopenClosedTerminalTab READ canReopenClosedTerminalTab NOTIFY terminalTabsChanged)
    Q_PROPERTY(QVariantList quickCommands READ quickCommands NOTIFY quickCommandsChanged)
    Q_PROPERTY(QString quickCommandOperationError READ quickCommandOperationError NOTIFY quickCommandsChanged)
    Q_PROPERTY(QVariantList terminalHistory READ terminalHistory NOTIFY terminalHistoryChanged)
    Q_PROPERTY(QVariantList actions READ actions NOTIFY actionRegistryChanged)
    Q_PROPERTY(QString terminalHistoryState READ terminalHistoryState NOTIFY terminalHistoryChanged)
    Q_PROPERTY(QString terminalHistoryError READ terminalHistoryError NOTIFY terminalHistoryChanged)
    Q_PROPERTY(QObject *activeSftpDirectoryModel READ activeSftpDirectoryModel NOTIFY sftpChanged)
    Q_PROPERTY(QObject *activeSftpPreviewSession READ activeSftpPreviewSession NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpPath READ activeSftpPath NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpHomePath READ activeSftpHomePath NOTIFY sftpChanged)
    Q_PROPERTY(QVariantList recentSftpPaths READ recentSftpPaths NOTIFY sftpChanged)
    Q_PROPERTY(QVariantList bookmarkedSftpPaths READ bookmarkedSftpPaths NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpPathBookmarked READ activeSftpPathBookmarked NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpState READ activeSftpState NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpError READ activeSftpError NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpViewMode READ activeSftpViewMode NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpSortColumn READ activeSftpSortColumn NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpSortAscending READ activeSftpSortAscending NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpDirectoriesFirst READ activeSftpDirectoriesFirst NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpShowModifiedColumn READ activeSftpShowModifiedColumn NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpShowSizeColumn READ activeSftpShowSizeColumn NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpShowTypeColumn READ activeSftpShowTypeColumn NOTIFY sftpChanged)
    Q_PROPERTY(QString activeSftpFilenameEncoding READ activeSftpFilenameEncoding NOTIFY sftpChanged)
    Q_PROPERTY(bool activeSftpFollowTerminalDirectory READ activeSftpFollowTerminalDirectory NOTIFY sftpChanged)
    Q_PROPERTY(QString activeTerminalWorkingDirectory READ activeTerminalWorkingDirectory NOTIFY sftpChanged)
    Q_PROPERTY(QVariantList transferTasks READ transferTasks NOTIFY transferTasksChanged)
    Q_PROPERTY(QVariantList transferBatches READ transferBatches NOTIFY transferTasksChanged)
    Q_PROPERTY(int activeTransferCount READ activeTransferCount NOTIFY transferTasksChanged)
    Q_PROPERTY(QString activeTerminalTabId READ activeTerminalTabId NOTIFY activeTerminalTabChanged)
    Q_PROPERTY(bool activeTerminalTabPinned READ activeTerminalTabPinned NOTIFY activeTerminalTabPinnedChanged)
    Q_PROPERTY(QVariantMap activeTerminalWorkspace READ activeTerminalWorkspace NOTIFY terminalWorkspaceChanged)
    Q_PROPERTY(QVariantMap activeRemoteTelemetry READ activeRemoteTelemetry NOTIFY remoteTelemetryChanged)
    Q_PROPERTY(QString terminalSearchQuery READ terminalSearchQuery NOTIFY terminalSearchChanged)
    Q_PROPERTY(int terminalSearchCurrent READ terminalSearchCurrent NOTIFY terminalSearchChanged)
    Q_PROPERTY(int terminalSearchTotal READ terminalSearchTotal NOTIFY terminalSearchChanged)
    Q_PROPERTY(bool terminalSearchCaseSensitive READ terminalSearchCaseSensitive NOTIFY terminalSearchChanged)
    Q_PROPERTY(QString themePreference READ themePreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(qreal backdropOpacity READ backdropOpacity NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString backdropPreference READ backdropPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString effectsTier READ effectsTier NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString terminalThemeId READ terminalThemeId NOTIFY terminalThemeChanged)
    Q_PROPERTY(QVariantMap themePolicy READ themePolicy NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QVariantMap terminalThemeColors READ terminalThemeColors NOTIFY terminalThemeChanged)
    Q_PROPERTY(QVariantList terminalThemes READ terminalThemes NOTIFY terminalThemesChanged)
    Q_PROPERTY(QString accentPreference READ accentPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString customAccent READ customAccent NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString uiFontFamily READ uiFontFamily NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString terminalFontFamily READ terminalFontFamily NOTIFY applicationSettingsChanged)
    Q_PROPERTY(qreal terminalFontSize READ terminalFontSize NOTIFY applicationSettingsChanged)
    Q_PROPERTY(int terminalFontWeight READ terminalFontWeight NOTIFY applicationSettingsChanged)
    Q_PROPERTY(qreal terminalLineHeight READ terminalLineHeight NOTIFY applicationSettingsChanged)
    Q_PROPERTY(qreal terminalCellWidth READ terminalCellWidth NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool showAllTerminalFonts READ showAllTerminalFonts NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool terminalLigatures READ terminalLigatures NOTIFY applicationSettingsChanged)
    Q_PROPERTY(qreal terminalBackgroundOpacity READ terminalBackgroundOpacity NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString cursorPreference READ cursorPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool cursorBlink READ cursorBlink NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool copyOnSelect READ copyOnSelect NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool keepSelectionAfterCopy READ keepSelectionAfterCopy NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool terminalSelectionPopupEnabled READ terminalSelectionPopupEnabled NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QVariantList terminalSelectionActions READ terminalSelectionActions NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool confirmMultilinePaste READ confirmMultilinePaste NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool multilinePasteConfirmationRequired READ multilinePasteConfirmationRequired NOTIFY
                   multilinePastePromptChanged)
    Q_PROPERTY(QString terminalRightClickBehavior READ terminalRightClickBehavior NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString terminalMiddleClickBehavior READ terminalMiddleClickBehavior NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString terminalWordDelimiters READ terminalWordDelimiters NOTIFY applicationSettingsChanged)
    Q_PROPERTY(int terminalScrollRows READ terminalScrollRows NOTIFY applicationSettingsChanged)
    Q_PROPERTY(int terminalHistoryLines READ terminalHistoryLines NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString localShellPreference READ localShellPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QVariantList availableLocalShells READ availableLocalShells NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool sftpShowHiddenFiles READ sftpShowHiddenFiles NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool sftpConfirmDelete READ sftpConfirmDelete NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool closeToTray READ closeToTray NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool closePaneOnSessionEnd READ closePaneOnSessionEnd NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool retainHistoryOnReconnect READ retainHistoryOnReconnect NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool preserveTerminalSessions READ preserveTerminalSessions NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool reopenLocalSessions READ reopenLocalSessions NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool reconnectRemoteSessions READ reconnectRemoteSessions NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QVariantMap windowInteractionSettings READ windowInteractionSettings NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QVariantMap windowsIntegrationSettings READ windowsIntegrationSettings NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool performanceMode READ performanceMode NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString languagePreference READ languagePreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiProviderPreference READ aiProviderPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiReasoningPreference READ aiReasoningPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiProxyPreference READ aiProxyPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiProxyUrl READ aiProxyUrl NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiProxyUsername READ aiProxyUsername NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool aiProxyPasswordConfigured READ aiProxyPasswordConfigured NOTIFY credentialVaultChanged)
    Q_PROPERTY(QString aiBaseUrl READ aiBaseUrl NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiEndpointPath READ aiEndpointPath NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiModel READ aiModel NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QStringList aiAvailableModels READ aiAvailableModels NOTIFY aiModelsChanged)
    Q_PROPERTY(bool aiModelsLoading READ aiModelsLoading NOTIFY aiModelsChanged)
    Q_PROPERTY(QString aiModelsError READ aiModelsError NOTIFY aiModelsChanged)
    Q_PROPERTY(bool aiWebSearchAvailable READ aiWebSearchAvailable NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool aiAutomaticContext READ aiAutomaticContext NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiPermissionPreference READ aiPermissionPreference NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool aiConversationHistoryEnabled READ aiConversationHistoryEnabled NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool aiDebugTraceEnabled READ aiDebugTraceEnabled NOTIFY applicationSettingsChanged)
    Q_PROPERTY(QString aiDebugTracePath READ aiDebugTracePath NOTIFY applicationSettingsChanged)
    Q_PROPERTY(bool aiApiKeyConfigured READ aiApiKeyConfigured NOTIFY credentialVaultChanged)
    Q_PROPERTY(bool aiChatGptConfigured READ aiChatGptConfigured NOTIFY credentialVaultChanged)
    Q_PROPERTY(QString aiChatGptAuthState READ aiChatGptAuthState NOTIFY aiSubscriptionAuthChanged)
    Q_PROPERTY(QString aiChatGptAccountId READ aiChatGptAccountId NOTIFY aiSubscriptionAuthChanged)
    Q_PROPERTY(QString aiChatGptAuthError READ aiChatGptAuthError NOTIFY aiSubscriptionAuthChanged)
    Q_PROPERTY(QVariantMap aiChatGptDeviceCode READ aiChatGptDeviceCode NOTIFY aiSubscriptionAuthChanged)
    Q_PROPERTY(QVariantMap aiChatGptUsage READ aiChatGptUsage NOTIFY aiSubscriptionUsageChanged)
    Q_PROPERTY(QObject *aiActivity READ aiActivity CONSTANT)
    Q_PROPERTY(QObject *aiConversationHistory READ aiConversationHistory CONSTANT)
    Q_PROPERTY(QObject *activeAiConversation READ activeAiConversation NOTIFY aiConversationChanged)
    Q_PROPERTY(QString activeAiState READ activeAiState NOTIFY aiConversationChanged)
    Q_PROPERTY(QString activeAiError READ activeAiError NOTIFY aiConversationChanged)
    Q_PROPERTY(QVariantMap activeAiErrorRecovery READ activeAiErrorRecovery NOTIFY aiConversationChanged)
    Q_PROPERTY(QString activeAiContextPreview READ activeAiContextPreview NOTIFY aiConversationChanged)
    Q_PROPERTY(QVariantList activeAiContextItems READ activeAiContextItems NOTIFY aiConversationChanged)
    Q_PROPERTY(QVariantMap activeAiCompaction READ activeAiCompaction NOTIFY aiConversationChanged)
    Q_PROPERTY(QVariantMap activeAiToolApproval READ activeAiToolApproval NOTIFY aiConversationChanged)
    Q_PROPERTY(QVariantList aiPermissionRules READ aiPermissionRules NOTIFY aiPermissionRulesChanged)
    Q_PROPERTY(QString aiPermissionRuleError READ aiPermissionRuleError NOTIFY aiPermissionRulesChanged)
    Q_PROPERTY(QVariantList aiQuickMessages READ aiQuickMessages NOTIFY aiQuickMessagesChanged)
    Q_PROPERTY(QString aiQuickMessageError READ aiQuickMessageError NOTIFY aiQuickMessagesChanged)
    Q_PROPERTY(QVariantList aiUserSkills READ aiUserSkills NOTIFY aiUserSkillsChanged)
    Q_PROPERTY(QString aiUserSkillsPath READ aiUserSkillsPath CONSTANT)
    Q_PROPERTY(QString aiUserSkillsState READ aiUserSkillsState NOTIFY aiUserSkillsChanged)
    Q_PROPERTY(QString aiUserSkillsError READ aiUserSkillsError NOTIFY aiUserSkillsChanged)
    Q_PROPERTY(QVariantMap aiPrivacyDiagnostics READ aiPrivacyDiagnostics NOTIFY aiPrivacyDiagnosticsChanged)
    Q_PROPERTY(QVariantList mcpServers READ mcpServers NOTIFY mcpConfigurationChanged)
    Q_PROPERTY(QVariantList mcpTools READ mcpTools NOTIFY mcpConfigurationChanged)
    Q_PROPERTY(QString mcpOperationError READ mcpOperationError NOTIFY mcpConfigurationChanged)
    Q_PROPERTY(QString credentialStoragePreference READ credentialStoragePreference NOTIFY credentialVaultChanged)
    Q_PROPERTY(QString effectiveCredentialStorage READ effectiveCredentialStorage NOTIFY credentialVaultChanged)
    Q_PROPERTY(bool portableVaultInitialized READ portableVaultInitialized NOTIFY credentialVaultChanged)
    Q_PROPERTY(bool portableVaultLocked READ portableVaultLocked NOTIFY credentialVaultChanged)
    Q_PROPERTY(QString credentialOperationError READ credentialOperationError NOTIFY credentialVaultChanged)
    Q_PROPERTY(QVariantList portForwardingRules READ portForwardingRules NOTIFY portForwardingRulesChanged)
    Q_PROPERTY(QString portForwardingOperationError READ portForwardingOperationError NOTIFY portForwardingRulesChanged)
    Q_PROPERTY(QObject *knownHosts READ knownHosts CONSTANT)
    Q_PROPERTY(QObject *keychain READ keychain CONSTANT)
    Q_PROPERTY(QObject *connectionHistory READ connectionHistory CONSTANT)
    Q_PROPERTY(bool connectionHistoryEnabled READ connectionHistoryEnabled NOTIFY applicationSettingsChanged)

public:
    using LocalTerminalSessionFactory = std::function<std::unique_ptr<terminal::LocalTerminalSessionBackend>()>;
    explicit AppController(QObject *parent = nullptr);
    explicit AppController(const QString &profileStorePath, QObject *parent = nullptr);
    AppController(QString profileStorePath, QString knownHostsPath, QObject *parent = nullptr);
    AppController(QString profileStorePath, QString knownHostsPath, QString settingsPath, QObject *parent = nullptr);
    AppController(QString profileStorePath, QString knownHostsPath, LocalTerminalSessionFactory localSessionFactory,
                  QObject *parent = nullptr);
    AppController(QString profileStorePath, QString knownHostsPath, QString settingsPath,
                  LocalTerminalSessionFactory localSessionFactory, QObject *parent = nullptr);
    AppController(QString profileStorePath, QString knownHostsPath, QString settingsPath, QString credentialsPath,
                  config::StorageMode storageMode, QObject *parent = nullptr);
    AppController(QString profileStorePath, QString knownHostsPath, QString settingsPath, QString credentialsPath,
                  config::StorageMode storageMode, LocalTerminalSessionFactory localSessionFactory,
                  QObject *parent = nullptr);
    ~AppController() override;
    AppController(const AppController &) = delete;
    AppController &operator=(const AppController &) = delete;
    void attachTerminal(ui::TerminalItem *terminal);
    Q_INVOKABLE void attachTerminalViewport(const QString &paneId, QObject *viewport);
    Q_INVOKABLE void detachTerminalViewport(const QString &paneId, QObject *viewport);
    void shutdown() noexcept;
    Q_INVOKABLE void dismissStartupRecoveryNotice();
    [[nodiscard]] bool sshActive() const noexcept;
    [[nodiscard]] QString startupRecoveryNotice() const;
    [[nodiscard]] QString workspaceOperationMessage() const;
    [[nodiscard]] bool hostKeyPromptVisible() const noexcept;
    [[nodiscard]] QString hostKeyEndpoint() const;
    [[nodiscard]] QString hostKeyAlgorithm() const;
    [[nodiscard]] QString hostKeyFingerprint() const;
    [[nodiscard]] bool hostKeyChangedWarning() const noexcept;
    [[nodiscard]] QString defaultPrivateKeyPath() const;
    [[nodiscard]] QVariantList hostProfiles() const;
    [[nodiscard]] QVariantList recentHostProfiles() const;
    [[nodiscard]] QStringList hostProfileGroups() const;
    [[nodiscard]] QStringList collapsedHostSections() const;
    [[nodiscard]] QVariantList terminalTabs() const;
    [[nodiscard]] QVariantList sftpTerminalSources() const;
    [[nodiscard]] bool canReopenClosedTerminalTab() const noexcept;
    [[nodiscard]] QVariantList quickCommands() const;
    [[nodiscard]] QString quickCommandOperationError() const;
    [[nodiscard]] QVariantList terminalHistory() const;
    [[nodiscard]] QVariantList actions() const;
    [[nodiscard]] QString terminalHistoryState() const;
    [[nodiscard]] QString terminalHistoryError() const;
    [[nodiscard]] QObject *activeSftpDirectoryModel() const noexcept;
    [[nodiscard]] QObject *activeSftpPreviewSession() const noexcept;
    [[nodiscard]] QString activeSftpPath() const;
    [[nodiscard]] QString activeSftpHomePath() const;
    [[nodiscard]] QVariantList recentSftpPaths() const;
    [[nodiscard]] QVariantList bookmarkedSftpPaths() const;
    [[nodiscard]] bool activeSftpPathBookmarked() const;
    [[nodiscard]] QString activeSftpState() const;
    [[nodiscard]] QString activeSftpError() const;
    [[nodiscard]] QString activeSftpViewMode() const;
    [[nodiscard]] QString activeSftpSortColumn() const;
    [[nodiscard]] bool activeSftpSortAscending() const noexcept;
    [[nodiscard]] bool activeSftpDirectoriesFirst() const noexcept;
    [[nodiscard]] bool activeSftpShowModifiedColumn() const noexcept;
    [[nodiscard]] bool activeSftpShowSizeColumn() const noexcept;
    [[nodiscard]] bool activeSftpShowTypeColumn() const noexcept;
    [[nodiscard]] QString activeSftpFilenameEncoding() const;
    [[nodiscard]] bool activeSftpFollowTerminalDirectory() const noexcept;
    [[nodiscard]] QString activeTerminalWorkingDirectory() const;
    [[nodiscard]] QVariantList transferTasks() const;
    [[nodiscard]] QVariantList transferBatches() const;
    [[nodiscard]] int activeTransferCount() const noexcept;
    [[nodiscard]] QString activeTerminalTabId() const;
    [[nodiscard]] bool activeTerminalTabPinned() const;
    [[nodiscard]] QVariantMap activeTerminalWorkspace() const;
    [[nodiscard]] Q_INVOKABLE QVariantMap terminalWorkspace(const QString &workspaceId) const;
    [[nodiscard]] QVariantMap activeRemoteTelemetry() const;
    [[nodiscard]] QString terminalSearchQuery() const;
    [[nodiscard]] int terminalSearchCurrent() const noexcept;
    [[nodiscard]] int terminalSearchTotal() const noexcept;
    [[nodiscard]] bool terminalSearchCaseSensitive() const noexcept;
    [[nodiscard]] QString themePreference() const;
    [[nodiscard]] qreal backdropOpacity() const noexcept;
    [[nodiscard]] QString backdropPreference() const;
    [[nodiscard]] QString accentPreference() const;
    [[nodiscard]] QString customAccent() const;
    [[nodiscard]] QString uiFontFamily() const;
    [[nodiscard]] QString terminalFontFamily() const;
    [[nodiscard]] qreal terminalFontSize() const noexcept;
    [[nodiscard]] int terminalFontWeight() const noexcept;
    [[nodiscard]] qreal terminalLineHeight() const noexcept;
    [[nodiscard]] qreal terminalCellWidth() const noexcept;
    [[nodiscard]] bool showAllTerminalFonts() const noexcept;
    [[nodiscard]] bool terminalLigatures() const noexcept;
    [[nodiscard]] qreal terminalBackgroundOpacity() const noexcept;
    [[nodiscard]] QString cursorPreference() const;
    [[nodiscard]] bool cursorBlink() const noexcept;
    [[nodiscard]] bool copyOnSelect() const noexcept;
    [[nodiscard]] bool keepSelectionAfterCopy() const noexcept;
    [[nodiscard]] bool terminalSelectionPopupEnabled() const noexcept;
    [[nodiscard]] QVariantList terminalSelectionActions() const;
    [[nodiscard]] bool confirmMultilinePaste() const noexcept;
    [[nodiscard]] bool multilinePasteConfirmationRequired() const noexcept;
    Q_INVOKABLE bool applyMultilinePastePromptChoice(const QString &choice,
                                                     const QString &windowId = QStringLiteral("main"));
    [[nodiscard]] QString terminalRightClickBehavior() const;
    [[nodiscard]] QString terminalMiddleClickBehavior() const;
    [[nodiscard]] QString terminalWordDelimiters() const;
    [[nodiscard]] int terminalScrollRows() const noexcept;
    [[nodiscard]] int terminalHistoryLines() const noexcept;
    [[nodiscard]] QString localShellPreference() const;
    [[nodiscard]] QVariantList availableLocalShells() const;
    [[nodiscard]] bool sftpShowHiddenFiles() const noexcept;
    [[nodiscard]] bool sftpConfirmDelete() const noexcept;
    [[nodiscard]] bool closeToTray() const noexcept;
    [[nodiscard]] bool closePaneOnSessionEnd() const noexcept;
    [[nodiscard]] bool retainHistoryOnReconnect() const noexcept;
    [[nodiscard]] bool preserveTerminalSessions() const noexcept;
    [[nodiscard]] bool reopenLocalSessions() const noexcept;
    [[nodiscard]] bool reconnectRemoteSessions() const noexcept;
    Q_INVOKABLE bool saveSessionLifecycleSettings(bool closePaneOnEnd, bool preserveSessions, bool reopenLocal,
                                                  bool reconnectRemote, bool retainHistory = false);
    [[nodiscard]] QVariantMap windowInteractionSettings() const;
    Q_INVOKABLE bool saveWindowInteractionSettings(const QVariantMap &changes);
    [[nodiscard]] QVariantMap windowsIntegrationSettings() const;
    Q_INVOKABLE bool saveWindowsIntegrationSettings(const QVariantMap &values);
    [[nodiscard]] QByteArray explorerMenuConfiguration() const;
    [[nodiscard]] bool performanceMode() const noexcept;
    [[nodiscard]] QString languagePreference() const;
    [[nodiscard]] QString aiProviderPreference() const;
    [[nodiscard]] QString aiReasoningPreference() const;
    [[nodiscard]] QString aiProxyPreference() const;
    [[nodiscard]] QString aiProxyUrl() const;
    [[nodiscard]] QString aiProxyUsername() const;
    [[nodiscard]] bool aiProxyPasswordConfigured() const;
    [[nodiscard]] QString aiBaseUrl() const;
    [[nodiscard]] QString aiEndpointPath() const;
    [[nodiscard]] QString aiModel() const;
    [[nodiscard]] QStringList aiAvailableModels() const;
    [[nodiscard]] bool aiModelsLoading() const noexcept;
    [[nodiscard]] QString aiModelsError() const;
    [[nodiscard]] bool aiWebSearchAvailable() const noexcept;
    [[nodiscard]] bool aiAutomaticContext() const noexcept;
    [[nodiscard]] QString aiPermissionPreference() const;
    [[nodiscard]] bool aiConversationHistoryEnabled() const noexcept;
    [[nodiscard]] bool aiDebugTraceEnabled() const noexcept;
    [[nodiscard]] QString aiDebugTracePath() const;
    [[nodiscard]] bool aiApiKeyConfigured() const;
    [[nodiscard]] bool aiChatGptConfigured() const;
    [[nodiscard]] QString aiChatGptAuthState() const;
    [[nodiscard]] QString aiChatGptAccountId() const;
    [[nodiscard]] QString aiChatGptAuthError() const;
    [[nodiscard]] QVariantMap aiChatGptDeviceCode() const;
    [[nodiscard]] QVariantMap aiChatGptUsage() const;
    [[nodiscard]] QObject *aiActivity() noexcept;
    [[nodiscard]] QObject *aiConversationHistory() noexcept;
    [[nodiscard]] QObject *activeAiConversation() const noexcept;
    [[nodiscard]] QString activeAiState() const;
    [[nodiscard]] QString activeAiError() const;
    [[nodiscard]] QVariantMap activeAiErrorRecovery() const;
    [[nodiscard]] QString activeAiContextPreview() const;
    [[nodiscard]] QVariantList activeAiContextItems() const;
    [[nodiscard]] QVariantMap activeAiCompaction() const;
    [[nodiscard]] QVariantMap activeAiToolApproval() const;
    [[nodiscard]] QVariantList aiPermissionRules() const;
    [[nodiscard]] QString aiPermissionRuleError() const;
    [[nodiscard]] QVariantList aiQuickMessages() const;
    [[nodiscard]] QString aiQuickMessageError() const;
    [[nodiscard]] QVariantList aiUserSkills() const;
    [[nodiscard]] QString aiUserSkillsPath() const;
    [[nodiscard]] QString aiUserSkillsState() const;
    [[nodiscard]] QString aiUserSkillsError() const;
    [[nodiscard]] QVariantMap aiPrivacyDiagnostics() const;
    [[nodiscard]] QVariantList mcpServers() const;
    [[nodiscard]] QVariantList mcpTools() const;
    [[nodiscard]] QString mcpOperationError() const;
    void retranslateUiState();
    [[nodiscard]] QString credentialStoragePreference() const;
    [[nodiscard]] QString effectiveCredentialStorage() const;
    [[nodiscard]] bool portableVaultInitialized() const noexcept;
    [[nodiscard]] bool portableVaultLocked() const noexcept;
    [[nodiscard]] QString credentialOperationError() const;
    [[nodiscard]] QVariantList portForwardingRules() const;
    [[nodiscard]] QString portForwardingOperationError() const;
    [[nodiscard]] QObject *knownHosts() const noexcept;
    [[nodiscard]] QObject *keychain() const noexcept;
    [[nodiscard]] QObject *connectionHistory() const noexcept;
    [[nodiscard]] bool connectionHistoryEnabled() const noexcept;
    Q_INVOKABLE bool setConnectionHistoryEnabled(bool enabled);
    [[nodiscard]] QString effectsTier() const;
    Q_INVOKABLE bool saveEffectsTier(const QString &tier);
    // Terminal theme library (ADR 0121); the active theme is the preview if one runs.
    [[nodiscard]] QString terminalThemeId() const;
    [[nodiscard]] QVariantMap themePolicy() const;
    Q_INVOKABLE bool saveThemePolicy(const QString &mode, const QString &fixed, const QString &light,
                                     const QString &dark);
    Q_INVOKABLE void setSystemDarkMode(bool dark);
    [[nodiscard]] QVariantMap terminalThemeColors() const;
    [[nodiscard]] QVariantList terminalThemes() const;
    Q_INVOKABLE QVariantMap terminalThemeColorsFor(const QString &id) const;
    Q_INVOKABLE bool saveTerminalTheme(const QString &id);
    Q_INVOKABLE void previewTerminalTheme(const QString &id);
    Q_INVOKABLE void endTerminalThemePreview();
    Q_INVOKABLE QVariantMap importTerminalThemeFile(const QUrl &file);
    Q_INVOKABLE bool removeTerminalTheme(const QString &id);
    Q_INVOKABLE QObject *createSftpLocalPane(QObject *owner);
    Q_INVOKABLE QObject *openSftpBrowsePane(const QString &sourceId, bool fromTerminal = false);
    Q_INVOKABLE bool enqueueSftpWorkspaceTransfer(QObject *connection, QObject *localBrowser,
                                                  const QStringList &localSources);
    Q_INVOKABLE bool enqueueSftpWorkspaceLocalCopy(QObject *source, QObject *target, const QStringList &paths);
    Q_INVOKABLE bool enqueueSftpWorkspaceRemoteCopy(QObject *source, QObject *target, const QString &path);
    Q_INVOKABLE bool enqueueSftpWorkspaceRemoteBatch(QObject *source, QObject *target, const QStringList &paths);
    Q_INVOKABLE bool enqueueSftpWorkspaceDrop(QObject *source, QObject *target, const QString &sourceDirectory,
                                              const QString &destinationDirectory, const QStringList &paths);
    Q_INVOKABLE bool enqueueSftpWorkspaceUploadDrop(QObject *target, const QString &destinationDirectory,
                                                    const QStringList &urls);
    Q_INVOKABLE bool enqueueSftpSidebarUploadDrop(QObject *session, const QString &destinationDirectory,
                                                  const QStringList &urls);
    Q_INVOKABLE QString startLocalTerminal();
    [[nodiscard]] QString openLocalDirectory(const QString &directory, const QString &shellId = {});
    [[nodiscard]] bool openLaunchRequest(const config::ApplicationLaunchRequest &request);
    Q_INVOKABLE bool completeLaunchAuthentication(const QString &secret, const QString &proxySecret, bool cancelled);
    void setGlobalShortcutHandler(std::function<bool(const QString &, bool)> handler);
    Q_INVOKABLE QVariantMap terminalWindowState(const QString &id) const;
    Q_INVOKABLE bool rememberTerminalWindow(const QVariantMap &state);
    Q_INVOKABLE QString startLocalTerminalWithShell(const QString &shellId);
    Q_INVOKABLE bool activateTerminalTab(const QString &id);
    Q_INVOKABLE bool closeTerminalTab(const QString &id, const QString &successorId = {});
    Q_INVOKABLE bool duplicateTerminalTab(const QString &id);
    Q_INVOKABLE bool reopenLastClosedTerminalTab();
    Q_INVOKABLE bool closeOtherTerminalTabs(const QString &id);
    Q_INVOKABLE bool closeTerminalTabsToRight(const QString &id);
    Q_INVOKABLE bool moveTerminalTab(const QString &id, int targetIndex);
    Q_INVOKABLE bool toggleActiveTerminalTabPinned();
    Q_INVOKABLE bool setTerminalTabTitle(const QString &id, const QString &title);
    [[nodiscard]] Q_INVOKABLE QVariantMap activeCommandBlockActions() const;
    Q_INVOKABLE bool copyLastTerminalCommand();
    Q_INVOKABLE bool copyLastTerminalCommandOutput();
    Q_INVOKABLE bool activateTerminalPane(const QString &paneId);
    Q_INVOKABLE bool splitActiveTerminal(const QString &orientation, bool duplicateActive = false,
                                         const QString &profileId = {}, const QString &shellId = {});
    Q_INVOKABLE bool moveTerminalPane(const QString &paneId, const QString &targetPaneId, const QString &orientation,
                                      bool placeAfter);
    Q_INVOKABLE bool retryQuarantinedTerminalPane(const QString &paneId);
    Q_INVOKABLE bool closeActiveTerminalPane();
    Q_INVOKABLE bool focusRelativeTerminalPane(int offset);
    Q_INVOKABLE bool resizeActiveTerminalPane(qreal delta);
    Q_INVOKABLE bool setTerminalSplitRatio(const QString &splitNodeId, qreal ratio);
    Q_INVOKABLE bool swapActiveTerminalPane(int offset);
    Q_INVOKABLE QString extractTerminalPaneToTab(const QString &paneId);
    Q_INVOKABLE QString detachTerminalPane(const QString &paneId);
    Q_INVOKABLE bool detachTerminalWorkspace(const QString &workspaceId);
    Q_INVOKABLE bool reattachTerminalWorkspace(const QString &workspaceId);
    Q_INVOKABLE bool insertTerminalWorkspace(const QString &workspaceId, int targetIndex,
                                             const QString &windowId = QStringLiteral("main"));
    Q_INVOKABLE bool terminalWorkspaceHasActiveSessions(const QString &workspaceId) const;
    Q_INVOKABLE bool mergeTerminalWorkspace(const QString &workspaceId, const QString &targetPaneId,
                                            const QString &orientation, bool placeAfter);
    Q_INVOKABLE void searchTerminal(const QString &query, bool backwards, bool caseSensitive);
    Q_INVOKABLE bool searchTerminalSelection();
    Q_INVOKABLE bool highlightTerminalSelection();
    Q_INVOKABLE bool unhighlightTerminalSelection();
    Q_INVOKABLE bool undoTerminalKeywordHighlight(const QString &tabId, const QString &ruleId);
    Q_INVOKABLE void clearTerminalSearch();
    Q_INVOKABLE bool toggleTerminalWorkbench(const QString &page);
    Q_INVOKABLE bool ensureSftpBrowser();
    Q_INVOKABLE void closeTerminalWorkbench();
    Q_INVOKABLE void setTerminalWorkbenchWidth(qreal width);
    Q_INVOKABLE void moveTerminalWorkbench();
    Q_INVOKABLE void toggleTerminalComposer();
    Q_INVOKABLE void setTerminalComposerHeight(qreal height);
    Q_INVOKABLE bool copyActiveTerminalAddress();
    Q_INVOKABLE bool copyActiveSftpPath();
    Q_INVOKABLE bool insertTerminalCommand(const QString &command);
    Q_INVOKABLE bool insertLocalFilePath(const QString &path);
    Q_INVOKABLE bool openTerminalLink(const QString &uri);
    Q_INVOKABLE bool runTerminalCommand(const QString &command);
    Q_INVOKABLE bool startTerminalLog(const QString &localFileUrl);
    Q_INVOKABLE void stopTerminalLog();
    Q_INVOKABLE bool setActiveKeywordHighlightEnabled(bool enabled);
    Q_INVOKABLE bool saveActiveKeywordHighlightRule(const QString &id, const QString &pattern,
                                                    const QString &foreground, const QString &background, bool enabled,
                                                    bool caseSensitive);
    Q_INVOKABLE bool deleteActiveKeywordHighlightRule(const QString &id);
    Q_INVOKABLE bool setActiveTerminalEncoding(const QString &encoding);
    Q_INVOKABLE bool setActiveTerminalAppearance(const QString &fontFamily, qreal fontSize, bool ligatures,
                                                 qreal backgroundOpacity, const QString &cursor,
                                                 const QString &foreground, const QString &background,
                                                 int fontWeight = 400, qreal lineHeight = 1.0, qreal cellWidth = 1.0);
    Q_INVOKABLE bool resetActiveTerminalAppearance();
    Q_INVOKABLE bool startTerminalScriptRecording();
    Q_INVOKABLE bool pauseTerminalScriptRecording();
    Q_INVOKABLE bool resumeTerminalScriptRecording();
    Q_INVOKABLE bool stopTerminalScriptRecording();
    Q_INVOKABLE bool replayTerminalScriptRecording();
    Q_INVOKABLE bool copyTerminalScriptRecording();
    Q_INVOKABLE bool saveTerminalScriptRecordingAsScript(const QString &name, const QString &description = {});
    Q_INVOKABLE void clearTerminalScriptRecording();
    Q_INVOKABLE bool saveQuickCommand(const QString &id, const QString &name, const QString &command,
                                      const QString &description, const QString &shellScope);
    Q_INVOKABLE bool saveScript(const QVariantMap &script);
    [[nodiscard]] Q_INVOKABLE QVariantMap renderScript(const QString &id, const QVariantMap &values) const;
    Q_INVOKABLE bool runScript(const QString &id, const QVariantMap &values, const QString &targetSessionId);
    Q_INVOKABLE bool cancelScript(const QString &targetSessionId);
    Q_INVOKABLE bool deleteQuickCommand(const QString &id);
    Q_INVOKABLE bool moveQuickCommand(const QString &id, int targetIndex);
    Q_INVOKABLE bool importQuickCommands(const QString &localFileUrl);
    Q_INVOKABLE bool exportQuickCommands(const QString &localFileUrl);
    Q_INVOKABLE bool exportWorkspace(const QString &localFileUrl);
    Q_INVOKABLE bool importWorkspace(const QString &localFileUrl);
    Q_INVOKABLE bool importOpenSshConfig(const QString &localFileUrl = {});
    Q_INVOKABLE void refreshTerminalHistory();
    Q_INVOKABLE void refreshSessionHistory();
    Q_INVOKABLE void setTerminalTelemetryVisible(bool visible);
    Q_INVOKABLE void refreshRemoteTelemetry();
    Q_INVOKABLE void refreshSftpDirectory();
    Q_INVOKABLE bool navigateSftpDirectory(const QString &remotePath);
    Q_INVOKABLE bool navigateSftpHome();
    Q_INVOKABLE bool navigateSftpParent();
    Q_INVOKABLE bool toggleActiveSftpBookmark();
    Q_INVOKABLE bool setSftpViewMode(const QString &mode);
    Q_INVOKABLE bool setSftpSort(const QString &column, bool ascending);
    Q_INVOKABLE bool setSftpDirectoriesFirst(bool enabled);
    Q_INVOKABLE bool setSftpVisibleColumns(bool modified, bool size, bool type);
    Q_INVOKABLE bool setSftpFilenameEncoding(const QString &encoding);
    Q_INVOKABLE bool navigateSftpToTerminalDirectory();
    Q_INVOKABLE bool setSftpFollowTerminalDirectory(bool enabled);
    Q_INVOKABLE bool createSftpDirectory(const QString &name);
    Q_INVOKABLE bool createSftpFile(const QString &name);
    Q_INVOKABLE bool renameSftpEntry(const QString &remotePath, const QString &newName);
    Q_INVOKABLE bool removeSftpEntry(const QString &remotePath, bool directory);
    Q_INVOKABLE bool enqueueSftpDownload(const QString &remotePath, const QString &localFileUrl, qulonglong totalBytes,
                                         qlonglong modifiedUtcSeconds = -1);
    Q_INVOKABLE bool enqueueSftpUpload(const QString &localFileUrl);
    Q_INVOKABLE bool enqueueSftpUploadBatch(const QStringList &localFileUrls);
    Q_INVOKABLE bool enqueueSftpDownloadBatch(const QStringList &remotePaths, const QString &localDirectoryUrl);
    Q_INVOKABLE void cancelTransferBatch(const QString &batchId);
    Q_INVOKABLE void pauseTransferBatch(const QString &batchId);
    Q_INVOKABLE void resumeTransferBatch(const QString &batchId);
    Q_INVOKABLE void retryTransferBatch(const QString &batchId);
    Q_INVOKABLE void dismissTransferBatch(const QString &batchId);
    Q_INVOKABLE void cancelTransfer(const QString &taskId);
    Q_INVOKABLE void pauseTransfer(const QString &taskId);
    Q_INVOKABLE void resumeTransfer(const QString &taskId);
    Q_INVOKABLE void retryTransfer(const QString &taskId);
    Q_INVOKABLE void pauseAllTransfers();
    Q_INVOKABLE void resumeAllTransfers();
    Q_INVOKABLE void cancelAllTransfers();
    Q_INVOKABLE bool copyTransferPath(const QString &taskId);
    Q_INVOKABLE bool openTransferTarget(const QString &taskId);
    Q_INVOKABLE void dismissTransfer(const QString &taskId);
    Q_INVOKABLE void clearFinishedTransfers();
    Q_INVOKABLE void resolveTransferConflict(const QString &taskId, const QString &action,
                                             const QString &renamedDestinationPath = {},
                                             bool applyToRemainingBatch = false);
    Q_INVOKABLE bool triggerAction(const QString &actionId);
    [[nodiscard]] Q_INVOKABLE QVariantMap setActionShortcut(const QString &actionId, const QString &shortcut);
    [[nodiscard]] Q_INVOKABLE QVariantMap setActionShortcuts(const QString &actionId, const QStringList &shortcuts);
    [[nodiscard]] Q_INVOKABLE QVariantMap editActionShortcutFromKey(const QString &actionId, int index, int key,
                                                                    int modifiers);
    [[nodiscard]] Q_INVOKABLE QVariantMap setActionShortcutFromKey(const QString &actionId, int key, int modifiers);
    Q_INVOKABLE bool setGlobalShortcutFromKey(int key, int modifiers);
    Q_INVOKABLE bool resetActionShortcut(const QString &actionId);
    Q_INVOKABLE bool resetAllActionShortcuts();
    Q_INVOKABLE bool connectPrivateKey(const QString &host, int port, const QString &username,
                                       const QString &privateKeyPath, const QString &passphrase);
    Q_INVOKABLE bool connectPassword(const QString &host, int port, const QString &username, const QString &password);
    Q_INVOKABLE bool saveHostProfile(const QString &id, const QString &name, const QString &host, int port,
                                     const QString &username, const QString &authentication,
                                     const QString &privateKeyPath, bool privateKeyPassphraseRequired,
                                     const QString &group);
    Q_INVOKABLE bool
    saveHostProfileWithCredential(const QString &id, const QString &name, const QString &host, int port,
                                  const QString &username, const QString &authentication, const QString &privateKeyPath,
                                  bool privateKeyPassphraseRequired, const QString &group, const QString &secret,
                                  bool rememberCredential, const QVariantMap &sessionOptions = {},
                                  const QVariantMap &proxyOptions = {}, const QString &proxySecret = {},
                                  bool rememberProxyCredential = false, const QVariantMap &routeOptions = {});
    Q_INVOKABLE bool saveAndConnectHostProfile(const QString &id, const QString &name, const QString &host, int port,
                                               const QString &username, const QString &authentication,
                                               const QString &privateKeyPath, bool privateKeyPassphraseRequired,
                                               const QString &group, const QString &secret, bool rememberCredential,
                                               const QVariantMap &sessionOptions = {},
                                               const QVariantMap &proxyOptions = {}, const QString &proxySecret = {},
                                               bool rememberProxyCredential = false,
                                               const QVariantMap &routeOptions = {});
    Q_INVOKABLE bool duplicateHostProfile(const QString &id);
    Q_INVOKABLE bool deleteHostProfile(const QString &id);
    Q_INVOKABLE bool clearRecentHostProfiles();
    Q_INVOKABLE bool setHostSectionCollapsed(const QString &sectionId, bool collapsed);
    Q_INVOKABLE bool forgetHostCredential(const QString &id);
    Q_INVOKABLE bool saveHostCredential(const QString &id, const QString &secret);
    Q_INVOKABLE bool saveProxyCredential(const QString &id, const QString &secret);
    [[nodiscard]] Q_INVOKABLE QString readHostCredential(const QString &id);
    [[nodiscard]] Q_INVOKABLE QString readProxyCredential(const QString &id);
    Q_INVOKABLE bool connectHostProfile(const QString &id, const QString &secret, const QString &proxySecret = {});
    Q_INVOKABLE bool reconnectTerminalTab(const QString &id);
    Q_INVOKABLE bool reopenLocalTerminalTab(const QString &id);
    Q_INVOKABLE bool cancelTerminalReconnect(const QString &id);
    [[nodiscard]] Q_INVOKABLE QVariantMap parseQuickConnectTarget(const QString &target) const;
    Q_INVOKABLE bool connectQuick(const QString &target, const QString &authentication, const QString &privateKeyPath,
                                  bool privateKeyPassphraseRequired, const QString &secret, bool saveProfile,
                                  const QString &profileName, const QString &group);
    Q_INVOKABLE bool saveApplicationSettings(
        const QString &theme, qreal backdropOpacity, const QString &backdrop, const QString &accent,
        const QString &customAccent, const QString &uiFontFamily, const QString &fontFamily, qreal fontSize,
        bool showAllFonts, bool ligatures, qreal terminalBackgroundOpacity, const QString &cursor,
        bool cursorShouldBlink, bool shouldCopyOnSelect, bool shouldKeepSelectionAfterCopy,
        bool shouldConfirmMultilinePaste, const QString &language, bool shouldShowHiddenSftpFiles,
        bool shouldConfirmSftpDelete, bool shouldCloseToTray = false, bool shouldPreferPerformance = false,
        const QString &terminalRightClickBehavior = {}, const QString &terminalMiddleClickBehavior = {},
        const QString &terminalWordDelimiters = {}, int terminalScrollRows = 3, int terminalHistoryLines = 10000,
        int fontWeight = 0, qreal lineHeight = 0.0, qreal cellWidth = 0.0);
    Q_INVOKABLE bool saveLocalShellPreference(const QString &preference);
    Q_INVOKABLE bool saveTerminalSelectionPopupSettings(bool enabled, const QVariantList &actions);
    Q_INVOKABLE void refreshLocalShells();
    [[nodiscard]] Q_INVOKABLE QVariantList commandPaletteItems() const;
    Q_INVOKABLE bool triggerCommandPaletteItem(const QVariantMap &item);
    Q_INVOKABLE bool saveAiProviderSettings(const QString &provider, const QString &baseUrl,
                                            const QString &endpointPath, const QString &model, bool automaticContext,
                                            const QString &permissionMode);
    Q_INVOKABLE bool saveAiProviderConfiguration(const QString &provider, const QString &baseUrl, const QString &model,
                                                 bool automaticContext, const QString &permissionMode,
                                                 const QString &apiKey, bool debugTraceEnabled,
                                                 const QString &reasoningPreference);
    [[nodiscard]] Q_INVOKABLE QVariantMap aiReasoningCapabilities(const QString &provider, const QString &model) const;
    Q_INVOKABLE void refreshAiModels(const QString &provider, const QString &baseUrl, const QString &apiKey);
    [[nodiscard]] Q_INVOKABLE QString aiProviderEndpointPreview(const QString &provider, const QString &baseUrl) const;
    Q_INVOKABLE bool saveAiApiKey(const QString &apiKey);
    Q_INVOKABLE bool removeAiApiKey();
    Q_INVOKABLE bool saveAiProxySettings(const QString &mode, const QString &url, const QString &username,
                                         const QString &password);
    Q_INVOKABLE bool removeAiProxyPassword();
    Q_INVOKABLE bool beginAiChatGptSignIn();
    Q_INVOKABLE bool beginAiChatGptDeviceSignIn();
    Q_INVOKABLE void cancelAiChatGptSignIn();
    Q_INVOKABLE bool openAiChatGptDeviceVerification();
    Q_INVOKABLE bool copyAiChatGptDeviceCode();
    Q_INVOKABLE bool signOutAiChatGpt();
    Q_INVOKABLE void refreshAiChatGptUsage();
    Q_INVOKABLE bool saveMcpServer(const QString &id, const QString &nameSpace, const QString &program,
                                   const QStringList &arguments, const QString &workingDirectory, const QString &trust,
                                   bool enabled);
    Q_INVOKABLE bool removeMcpServer(const QString &id);
    Q_INVOKABLE bool restartMcpServer(const QString &id);
    Q_INVOKABLE bool setMcpToolApproved(const QString &serverId, const QString &exposedName,
                                        const QString &schemaDigest, bool approved);
    Q_INVOKABLE bool setAiConversationHistoryEnabled(bool enabled);
    Q_INVOKABLE bool restoreAiConversationHistory(const QString &conversationId);
    Q_INVOKABLE bool sendAiMessage(const QString &prompt);
    Q_INVOKABLE bool sendAiCommandRequest(const QString &prompt);
    Q_INVOKABLE bool sendAiMessageWithSkills(const QString &prompt, const QStringList &skillIds);
    Q_INVOKABLE bool sendAiCommandRequestWithSkills(const QString &prompt, const QStringList &skillIds);
    Q_INVOKABLE bool sendAiPrompt(const QString &prompt, bool commandRequest, const QStringList &skillIds,
                                  bool webSearchEnabled);
    Q_INVOKABLE bool setAiPermissionMode(const QString &mode);
    Q_INVOKABLE bool explainAiLastFailure();
    Q_INVOKABLE bool cancelAiMessage();
    Q_INVOKABLE bool approveAiTool();
    Q_INVOKABLE bool denyAiTool();
    Q_INVOKABLE bool approveAiToolWithRule(const QString &duration, const QString &matcher, const QString &pattern);
    Q_INVOKABLE bool denyAiToolWithRule(const QString &duration, const QString &matcher, const QString &pattern);
    Q_INVOKABLE bool updateAiPermissionRule(const QString &id, const QString &matcher, const QString &pattern,
                                            bool enabled);
    Q_INVOKABLE bool deleteAiPermissionRule(const QString &id);
    Q_INVOKABLE bool saveAiQuickMessage(const QString &id, const QString &name, const QString &slug,
                                        const QString &content, const QString &description);
    Q_INVOKABLE bool deleteAiQuickMessage(const QString &id);
    Q_INVOKABLE void ensureAiUserSkillsLoaded();
    Q_INVOKABLE void reloadAiUserSkills();
    Q_INVOKABLE bool openAiUserSkillsDirectory();
    Q_INVOKABLE bool retryAiMessage();
    Q_INVOKABLE bool compactAiConversation();
    Q_INVOKABLE void dismissAiCompactionNotice();
    Q_INVOKABLE void clearAiConversation();
    Q_INVOKABLE void clearAiActivity();
    Q_INVOKABLE [[nodiscard]] bool exportAiConversation(const QString &localFileUrl) const;
    Q_INVOKABLE [[nodiscard]] bool exportAiActivity(const QString &localFileUrl) const;
    Q_INVOKABLE bool copyAiText(const QString &text);
    Q_INVOKABLE bool attachAiSelection();
    Q_INVOKABLE bool attachAiRecentCommands(int count);
    Q_INVOKABLE bool attachAiTextFiles(const QStringList &localFileUrls);
    Q_INVOKABLE bool attachAiImageFiles(const QStringList &localFileUrls);
    Q_INVOKABLE bool attachAiClipboardContent();
    Q_INVOKABLE bool removeAiContextItem(const QString &itemId);
    Q_INVOKABLE bool setAiContextItemPinned(const QString &itemId, bool pinned);
    Q_INVOKABLE void resetAiContextItems();
    Q_INVOKABLE bool resetApplicationSettings();
    [[nodiscard]] Q_INVOKABLE QVariantMap applicationSettingsDefaults() const;
    Q_INVOKABLE bool initializePortableCredentialVault(const QString &masterPassword);
    Q_INVOKABLE bool unlockPortableCredentialVault(const QString &masterPassword);
    Q_INVOKABLE bool changePortableVaultMasterPassword(const QString &masterPassword);
    Q_INVOKABLE void lockPortableCredentialVault();
    Q_INVOKABLE bool migrateCredentialStorage(const QString &target, bool removeSource);
    Q_INVOKABLE bool removeAllSavedCredentials();
    Q_INVOKABLE bool clearCredentialStorage(const QString &target);
    Q_INVOKABLE bool savePortForwardingRule(const QString &id, const QString &label, const QString &profileId,
                                            const QString &type, const QString &bindHost, int bindPort,
                                            const QString &destinationHost, int destinationPort, bool autoStart);
    Q_INVOKABLE bool duplicatePortForwardingRule(const QString &id);
    Q_INVOKABLE bool copyPortForwardingBindEndpoint(const QString &id);
    Q_INVOKABLE bool deletePortForwardingRule(const QString &id);
    Q_INVOKABLE bool startPortForwardingRule(const QString &id);
    Q_INVOKABLE void stopPortForwardingRule(const QString &id);
    Q_INVOKABLE void acceptHostKey(bool remember);
    Q_INVOKABLE void rejectHostKey();

signals:
    void sshActiveChanged();
    void hostKeyPromptChanged();
    void hostProfilesChanged();
    void hostWorkspaceChanged();
    void terminalTabsChanged();
    void quickCommandsChanged();
    void terminalHistoryChanged();
    void sftpChanged();
    void transferTasksChanged();
    void transferNotificationRequested(const QVariantMap &notification);
    void terminalNotificationRequested(const QVariantMap &notification);
    void terminalKeywordHighlightAdded(const QString &tabId, const QString &ruleId, const QString &pattern);
    void transferConflictRequested(const QString &taskId, const QVariantMap &conflict);
    void actionRegistryChanged();
    void actionRequested(const QString &actionId);
    void localDirectoryOpened(const QString &tabId);
    void launchAuthenticationRequested(const QVariantMap &details);
    void launchFailed(const QString &message);
    void launchOpened(const QString &workspaceId, bool detached);
    void activeTerminalTabChanged();
    void activeTerminalTabPinnedChanged();
    void terminalWorkspaceChanged();
    void terminalWindowStateRequested();
    void terminalSearchChanged();
    void remoteTelemetryChanged();
    void applicationSettingsChanged();
    void multilinePastePromptChanged();
    void terminalThemeChanged();
    void terminalThemesChanged();
    void credentialVaultChanged();
    void aiConversationChanged();
    void aiPermissionRulesChanged();
    void aiQuickMessagesChanged();
    void aiUserSkillsChanged();
    void aiModelsChanged();
    void aiSubscriptionAuthChanged();
    void aiSubscriptionUsageChanged();
    void aiPrivacyDiagnosticsChanged();
    void mcpConfigurationChanged();
    void portForwardingRulesChanged();
    void startupRecoveryNoticeChanged();
    void workspaceOperationChanged();
    void openSshConfigImportCompleted(QVariantList hosts, QString error);

private:
    friend class AppControllerTestAccess;
    Q_SIGNAL void terminalHistoryTaskCompleted(const QString &tabId, quint64 requestId, ShellHistoryEntries entries,
                                               const QString &error);
    Q_SIGNAL void aiTextAttachmentTaskCompleted(const QString &tabId, AiTextAttachments attachments,
                                                const QStringList &rejectedFiles);
    Q_SIGNAL void aiImageAttachmentTaskCompleted(const QString &tabId, AiImageAttachments attachments,
                                                 const QStringList &rejectedFiles);
    Q_SIGNAL void aiUserSkillTaskCompleted(quint64 requestGeneration, AiUserSkills skills, bool succeeded);
    Q_SIGNAL void scriptOutputObserved(const QString &tabId, const QByteArray &bytes);
    Q_SIGNAL void portForwardingSnapshotReady(const QString &ruleId, int state, int failure, qulonglong activeClients,
                                              qulonglong bytesFromClients, qulonglong bytesToClients,
                                              qulonglong rejectedClients);
    Q_SIGNAL void portForwardingHostKeyPromptRequested(const QString &ruleId, const QString &endpoint,
                                                       const QString &algorithm, const QString &fingerprint,
                                                       bool changed);

    using TerminalTab = TerminalSessionState;
    using TerminalTabKind = TerminalSessionKind;
    using TerminalSelectionAction = ztermy::TerminalSelectionAction;
    using ClosedTerminalDescription = ClosedTerminalSession;

    struct PortForwardingRuntime;

    void connectTerminalSignals(ui::TerminalItem &terminal, const QString &paneId);
    void connectLocalTabSignals(TerminalTab &tab);
    void updateTerminalStatus(TerminalTab &tab, const terminal::TerminalSnapshotPtr &snapshot);
    void connectSshTabSignals(TerminalTab &tab);
    void scheduleTerminalTabsChanged();
    void flushTerminalTabsChanged();
    void connectSftpTabSignals(TerminalTab &tab);
    void initializeSessionLog(TerminalTab &tab);
    void initializeTerminalOutputSink(TerminalTab &tab);
    void initializeAiRuntime(TerminalTab &tab);
    void initializeAiPrivacySignals();
    void initializeAiDebugTrace();
    void configureAiDebugTrace();
    void appendAiDebugTrace(const QString &event, const QJsonObject &payload = {});
    void initializeAiConversationHistory();
    void loadAiPermissionRules();
    [[nodiscard]] bool replaceAndPersistAiPermissionRules(std::vector<ai::AiPermissionRule> rules);
    [[nodiscard]] bool applyPendingAiPermissionRule(TerminalTab &tab, const QString &duration, const QString &matcher,
                                                    const QString &pattern, ai::AiPermissionDisposition disposition);
    void persistAiConversation(const TerminalTab &tab);
    [[nodiscard]] ai::AiContextBundle buildAiContext(TerminalTab &tab, bool preferLastFailure);
    [[nodiscard]] ai::AiTerminalReadSnapshot aiReadSnapshot(const TerminalTab &tab) const;
    [[nodiscard]] bool requestTerminalSelectionAction(TerminalTab &tab, TerminalSelectionAction action);
    Q_SLOT void handleTerminalSelectedTextReady(const QString &tabId, const QString &text);
    void acceptAiSelectedText(TerminalTab &tab, const QString &text);
    [[nodiscard]] bool sendAiMessage(TerminalTab &tab, const QString &prompt, bool preferLastFailure,
                                     bool appendPrompt = true, bool commandRequest = false,
                                     const QStringList &selectedSkillIds = {}, bool webSearchEnabled = false);
    [[nodiscard]] std::expected<ai::AiTurnRunner::TurnId, ai::AiProviderError>
    startAiTurn(TerminalTab &tab, ai::AiProviderConfiguration configuration, ai::AiGenerationRequest generation,
                ai::AiTurnRunner::SecretLoader secretLoader, ai::AiTurnRunner::EventHandler eventHandler,
                ai::AiTurnRunner::FinishedHandler finishedHandler, ai::AiTurnRunner::RetryHandler retryHandler,
                ai::AiTurnRunner::JitterSource jitterSource, ai::AiTurnRunner::ToolHandler toolHandler,
                ai::AiTurnRunner::ToolOutputHandler toolOutputHandler,
                ai::AiTurnRunner::CompactionHandler compactionHandler = {});
    [[nodiscard]] bool aiTurnActive(const TerminalTab &tab) const noexcept;
    [[nodiscard]] ai::AiTurnRunner::TurnId activeAiTurnId(const TerminalTab &tab) const noexcept;
    [[nodiscard]] std::optional<ai::AiToolCall> pendingAiToolCall(const TerminalTab &tab) const;
    [[nodiscard]] bool completePendingAiTool(TerminalTab &tab, const ai::AiToolOutput &output);
    [[nodiscard]] bool cancelAiTurn(TerminalTab &tab);
    void handleAiStreamEvent(const QString &tabId, std::uint64_t assistantMessageId, const ai::AiStreamEvent &event);
    [[nodiscard]] ai::AiTurnRunner::ToolHandlingResult handleAiWaitCommand(TerminalTab &tab, const QString &tabId,
                                                                           const ai::AiToolCall &call,
                                                                           const ai::AiSessionTarget &turnTarget);
    [[nodiscard]] ai::AiTurnRunner::ToolHandlingResult handleAiRunCommand(TerminalTab &tab, const QString &tabId,
                                                                          const ai::AiToolCall &call,
                                                                          const ai::AiTerminalAction &action);
    [[nodiscard]] ai::AiTurnRunner::ToolHandlingResult
    handleAiTerminalFrameTool(TerminalTab &owner, const QString &ownerTabId, const ai::AiToolCall &call,
                              const ai::AiTerminalReadSnapshot &turnSnapshot);
    [[nodiscard]] std::string executeAiTerminalAction(TerminalTab &tab, const ai::AiTerminalAction &action);
    [[nodiscard]] std::string executeAiRunCommand(TerminalTab &tab, const ai::AiTerminalAction &action);
    [[nodiscard]] std::string executeAiWriteToPty(TerminalTab &tab, const ai::AiTerminalAction &action);
    [[nodiscard]] std::string executeAiInterruptCommand(TerminalTab &tab, const ai::AiTerminalAction &action);
    [[nodiscard]] std::string executeAiSaveRunbook(const ai::AiTerminalAction &action);
    [[nodiscard]] std::string executeAiSftpTransfer(TerminalTab &tab, const ai::AiTerminalAction &action);
    [[nodiscard]] std::string executeAiScrollbackRead(TerminalTab &tab, const ai::AiToolCall &call);
    [[nodiscard]] bool approveAiMcpTool(TerminalTab &tab);
    [[nodiscard]] bool denyAiMcpTool(TerminalTab &tab);
    void completeAiMcpTool(const QString &tabId, std::uint64_t generation, const ai::AiToolDispatchKey &dispatchKey,
                           const ai::AiToolCall &call, std::expected<std::string, QString> result);
    void recordAiActivity(const TerminalTab &tab, const ai::AiToolCall &call, const QString &state,
                          const QString &resultCode, bool sideEffecting, bool highRisk = false);
    void observeScriptOutput(const QString &tabId, const QByteArray &bytes);
    void dispatchScriptCommands(TerminalTab &tab, const std::vector<std::string> &commands);
    void initializeScriptExecutionTimer();
    void queueInput(const QByteArray &bytes);
    void queuePaste(const QByteArray &bytes);
    void dispatchInput(TerminalTab &tab, const QByteArray &bytes);
    void dispatchPaste(TerminalTab &tab, const QByteArray &bytes);
    void observeTerminalInput(TerminalTab &tab, const QByteArray &bytes);
    void observeUserInput(TerminalTab &tab, const QByteArray &bytes);
    [[nodiscard]] bool aiUserHasPendingLine(const TerminalTab &tab) const;
    void appendCapturedHistory(TerminalTab &tab, const QString &command);
    void startPendingLocalTerminal(const QString &tabId);
    void requestResize(quint16 columns, quint16 rows, quint32 cellWidthPixels, quint32 cellHeightPixels);
    void requestScroll(int rows);
    void requestSelection(quint16 startColumn, quint16 startRow, quint16 endColumn, quint16 endRow, bool rectangular);
    void clearSelection();
    void copySelection();
    void setHostKeyPrompt(QString endpoint, QString algorithm, QString fingerprint, bool changed);
    void clearHostKeyPrompt();
    void recordPersistenceRecovery();
    void loadHostProfiles();
    void loadPortForwardingRules();
    void initializeRuntime();
    void initializePortForwardingSignalBridges();
    [[nodiscard]] bool persistPortForwardingRules(const std::vector<forwarding::PortForwardingRule> &rules);
    void applyPortForwardingSnapshot(const std::string &ruleId, const forwarding::PortForwardingJobSnapshot &snapshot);
    [[nodiscard]] PortForwardingRuntime *findPortForwardingRuntime(std::string_view ruleId) noexcept;
    [[nodiscard]] const PortForwardingRuntime *findPortForwardingRuntime(std::string_view ruleId) const noexcept;
    void resolvePortForwardingHostKey(PortForwardingRuntime &runtime, ssh::UnknownHostKeyDecision decision) noexcept;
    void stopAllPortForwardingRules() noexcept;
    void loadApplicationSettings();
    void refreshLocalShellCatalog();
    void applyAiNetworkProxy();
    void initializeAiModelCatalogRefresh();
    void refreshConfiguredAiModels();
    void resetAiModelCatalog();
    void refreshAiModelsInternal(const QString &provider, const QString &baseUrl, const QString &apiKey,
                                 bool background);
    using AiSubscriptionAccessHandler =
        std::function<void(std::expected<security::SensitiveByteArray, ai::AiProviderError>, QString)>;
    void withAiChatGptAccessToken(AiSubscriptionAccessHandler handler);
    void completeAiChatGptSignIn(ai::OpenAiSubscriptionAuthSession::Result result);
    void startAiModelsRequest(const QNetworkRequest &request, quint64 generation, ai::AiProviderKind kind,
                              bool background, bool openAiSubscription);
    void refreshAiChatGptUsageInternal(bool background);
    void loadAiQuickMessages();
    void loadQuickCommands();
    void loadWorkspaceState();
    void applyOpenSshConfigImport(const QVariantList &hosts, const QString &error);
    void restoreTerminalWorkspaces();
    void initializeActionRegistry();
    [[nodiscard]] QVariantMap shortcutResult(const actions::ShortcutValidation &validation) const;
    void applyTerminalHistoryTaskResult(const QString &tabId, quint64 requestId, ShellHistoryEntries entries,
                                        const QString &error);
    void applyAiTextAttachmentTaskResult(const QString &tabId, AiTextAttachments attachments,
                                         const QStringList &rejectedFiles);
    void applyAiImageAttachmentTaskResult(const QString &tabId, AiImageAttachments attachments,
                                          const QStringList &rejectedFiles);
    void applyAiUserSkillTaskResult(quint64 requestGeneration, AiUserSkills skills, bool succeeded);
    void setQuickCommandOperationError(QString message);
    void setAiQuickMessageError(QString message);
    [[nodiscard]] QString aiUserSkillWarningText(ai::AiUserSkillWarning warning) const;
    [[nodiscard]] bool persistApplicationSettings(const config::ApplicationSettings &settings);
    [[nodiscard]] config::TerminalTheme activeTerminalTheme() const;
    void applyTerminalTheme(TerminalTab &tab) const;
    void applyTerminalThemeToSessions();
    [[nodiscard]] bool saveHostProfileInternal(const QString &id, const QString &name, const QString &host, int port,
                                               const QString &username, const QString &authentication,
                                               const QString &privateKeyPath, bool privateKeyPassphraseRequired,
                                               const QString &group, const QString &secret, bool rememberCredential,
                                               bool manageCredential, const QVariantMap &sessionOptions = {},
                                               const QVariantMap &proxyOptions = {}, const QString &proxySecret = {},
                                               bool rememberProxyCredential = false, bool manageProxyCredential = false,
                                               const QVariantMap &routeOptions = {});
    void setCredentialOperationError(QString message);
    [[nodiscard]] QString startLocalTerminalAt(const QString &workingDirectory, const QString &preferredTitle = {},
                                               const QString &shellPreference = {});
    [[nodiscard]] bool closeTabsInternal(const QStringList &ids, bool recordClosed, const QString &successorId = {});
    [[nodiscard]] bool closeTerminalPane(const QString &paneId);
    void recordClosedTerminal(const QString &workspaceId);
    [[nodiscard]] bool startSshConnection(ssh::SshConnectionRequest request, QString sourceProfileId = {});
    [[nodiscard]] bool startLaunchConnection(const config::ApplicationLaunchRequest &launch,
                                             security::SensitiveByteArray secret, const QString &proxySecret = {});
    void processNextLaunch();
    void finishLaunchCredentialRead(const config::ApplicationLaunchRequest &launch,
                                    const std::shared_ptr<security::SensitiveByteArray> &secret, bool readable);
    Q_SIGNAL void launchCredentialReadCompleted(const config::ApplicationLaunchRequest &launch,
                                                const std::shared_ptr<security::SensitiveByteArray> &secret,
                                                bool readable);
    QThreadPool m_launchWorker;
    QList<config::ApplicationLaunchRequest> m_launchQueue;
    std::optional<config::ApplicationLaunchRequest> m_pendingLaunch;
    bool m_launchBusy = false;
    [[nodiscard]] std::optional<ssh::SshConnectionRequest>
    connectionRequestForProfileBytes(const ssh::SshProfile &profile, security::SensitiveByteArray secret,
                                     const QString &proxySecret = {});
    [[nodiscard]] std::optional<ssh::SshConnectionRequest> connectionRequestForProfile(const ssh::SshProfile &profile,
                                                                                       const QString &secret = {},
                                                                                       const QString &proxySecret = {});
    void scheduleSshReconnect(TerminalTab &tab, ssh::SshFailureKind failure);
    void attemptSshReconnect(const QString &tabId, std::uint64_t generation);
    [[nodiscard]] bool startSftpSession(TerminalTab &tab);
    [[nodiscard]] std::expected<ssh::SshConnectionRequest, sftp::TransferCredentialError>
    sftpConnectionRequest(const TerminalTab &tab);
    [[nodiscard]] sftp::TransferRequestProvider transferRequestProvider(const QString &profileId);
    [[nodiscard]] static sftp::TransferRequestProvider terminalTransferRequestProvider(const TerminalTab &tab);
    void bindSshConnectionContext(TerminalTab &tab, const ssh::SshConnectionRequest &request);
    [[nodiscard]] bool enqueueSftpExternalUpload(const QString &endpointId,
                                                 const sftp::TransferRequestProvider &requestProvider,
                                                 const QString &filenameEncoding, const QString &currentDirectory,
                                                 const QString &destinationDirectory, const QStringList &urls);
    [[nodiscard]] bool enqueueSftpUploadBatchForTab(const TerminalTab &tab, const QStringList &localFileUrls,
                                                    const QString &destinationRoot);
    void initializeTransferManager();
    void applyTransferSnapshot(const sftp::TransferTasksPtr &tasks);
    void applyTransferBatchSnapshot(const sftp::TransferBatchesPtr &batches);
    void stopSftpSession(TerminalTab &tab);
    void deferSftpSessionStop(std::unique_ptr<sftp::SftpSession> session);
    void retireTerminalTab(std::unique_ptr<TerminalTab> tab);
    void reapClosedTerminalTabs();
    void reapStoppedSftpSession(sftp::SftpSession *session);
    void requestSftpDirectory(TerminalTab &tab, const QString &remotePath, int historyStep = 0);
    void applyWorkspaceState(TerminalTab &tab) const;
    void persistWorkspaceState(const TerminalTab &tab, bool recordRemotePath = false);
    void recordRecentConnection(TerminalTab &tab);
    [[nodiscard]] TerminalTab *activeTab();
    [[nodiscard]] const TerminalTab *activeTab() const;
    [[nodiscard]] TerminalTab *findTab(const QString &id);
    [[nodiscard]] const TerminalTab *findTab(const QString &id) const;
    [[nodiscard]] TerminalTab *findTabForPane(const QString &paneId);
    [[nodiscard]] const TerminalTab *findTabForPane(const QString &paneId) const;
    [[nodiscard]] workbench::TerminalWorkspaceLayout *findTerminalWorkspace(const QString &id);
    [[nodiscard]] const workbench::TerminalWorkspaceLayout *findTerminalWorkspace(const QString &id) const;
    [[nodiscard]] QString firstTabIdForWorkspace(const workbench::TerminalWorkspaceLayout &workspace) const;
    [[nodiscard]] QVariantMap terminalTabValue(const TerminalTab &tab, const QString &publicId) const;
    [[nodiscard]] QVariantMap terminalLayoutNodeValue(const workbench::TerminalWorkspaceLayout &workspace,
                                                      std::string_view nodeId) const;
    [[nodiscard]] bool persistTerminalWorkspaces();
    [[nodiscard]] bool saveWorkspaceStateCandidate(const workbench::WorkspaceState &candidate);
    [[nodiscard]] bool applyTerminalTransfer(const workbench::TerminalWorkspaceTransfer &transfer);
    void publishTerminalOwnership();
    [[nodiscard]] bool terminalWorkspaceCanTransfer(const QString &workspaceId) const;
    [[nodiscard]] workbench::WorkspaceState persistableWorkspaceState(const workbench::WorkspaceState &candidate) const;
    void emitActiveTerminalContextChanged(bool refreshViewports = true);
    void showTabInViewport(const TerminalTab &tab);
    void showAllTerminalViewports();
    void showActiveTab();
    [[nodiscard]] QVariantList keywordRulesVariant(const TerminalTab &tab) const;
    [[nodiscard]] bool persistKeywordRules(TerminalTab &tab);
    [[nodiscard]] bool deleteKeywordHighlightRule(TerminalTab &tab, const QString &id);
    [[nodiscard]] QVariantList recordedScriptStepsVariant(const TerminalTab &tab) const;
    void replayRecordedScriptStep(const QString &tabId, std::size_t index, std::uint64_t generation);
    void updateTelemetryVisibility();

    static constexpr std::size_t maximumTerminalTabs = 32;

    QPointer<ui::TerminalItem> m_terminal;
    QHash<QString, QPointer<ui::TerminalItem>> m_terminalViewports;
    QHash<QString, QPointer<QObject>> m_terminalInputBindings;
    LocalTerminalSessionFactory m_localSessionFactory;
    std::unique_ptr<windowing::WindowsProtectedClipboard> m_aiClipboard;
    ssh::SshProfileStore m_profileStore;
    ssh::SshKeychainStore m_keychainStore;
    ssh::SshKeychainCatalog m_keychain;
    forwarding::PortForwardingRuleStore m_portForwardingStore;
    config::ApplicationSettingsStore m_settingsStore;
    config::ApplicationSettings m_settings;
    std::function<bool(const QString &, bool)> m_globalShortcutHandler;
    config::TerminalThemeCatalog m_terminalThemes;
    QString m_previewTerminalThemeId;
    bool m_systemDarkMode = true;
    QString m_startupRecoveryNotice;
    QString m_workspaceOperationMessage;
    actions::ActionRegistry m_actionRegistry;
    workbench::ScriptStore m_scriptStore;
    QString m_legacyQuickCommandPath;
    workbench::WorkspaceStateStore m_workspaceStateStore;
    ai::AiActivityModel m_aiActivity;
    ai::AiPermissionRuleStore m_aiPermissionRuleStore;
    ai::AiQuickMessageStore m_aiQuickMessageStore;
    ai::AiUserSkillCatalog m_aiUserSkillCatalog;
    ai::McpRuntimeManager m_mcpRuntime;
    workbench::WorkspaceState m_workspaceState;
    std::vector<workbench::ScriptDefinition> m_scripts;
    QString m_quickCommandOperationError;
    std::unique_ptr<security::CredentialVaultCoordinator> m_credentialVaults;
    std::unique_ptr<ai::AiConversationHistoryModel> m_aiConversationHistory;
    std::unique_ptr<sftp::TransferManager> m_transferManager;
    std::unique_ptr<sftp::TransferBatchCoordinator> m_transferBatchCoordinator;
    QVariantList m_transferTasks;
    QVariantList m_transferBatches;
    security::CredentialStorage m_defaultCredentialStorage = security::CredentialStorage::Session;
    QString m_credentialOperationError;
    QString m_knownHostsPath;
    std::unique_ptr<ssh::KnownHostsController> m_knownHostsController;
    std::unique_ptr<ssh::KeychainController> m_keychainController;
    std::unique_ptr<logging::ConnectionHistoryController> m_connectionHistoryController;
    std::vector<ssh::SshProfile> m_profiles;
    std::vector<forwarding::PortForwardingRule> m_portForwardingRules;
    std::vector<std::unique_ptr<PortForwardingRuntime>> m_portForwardingRuntimes;
    QString m_portForwardingOperationError;
    QNetworkAccessManager m_aiNetwork;
    ai::ProviderHttpClient m_aiProviderClient{&m_aiNetwork};
    std::shared_ptr<logging::SessionLogWriter> m_aiDebugTrace;
    QString m_aiDebugTracePath;
    std::unique_ptr<ai::OpenAiSubscriptionAuthSession> m_aiSubscriptionAuth;
    std::unique_ptr<ai::OpenAiSubscriptionTokenRefresher> m_aiSubscriptionTokenRefresher;
    std::vector<AiSubscriptionAccessHandler> m_aiSubscriptionAccessHandlers;
    QPointer<QNetworkReply> m_aiModelsReply;
    QPointer<QNetworkReply> m_aiSubscriptionUsageReply;
    QStringList m_aiAvailableModels;
    QHash<QString, bool> m_aiModelReasoningSummarySupport;
    QString m_aiModelsError;
    QString m_aiPermissionRuleError;
    std::vector<ai::AiQuickMessage> m_aiQuickMessages;
    QString m_aiQuickMessageError;
    std::vector<ai::AiUserSkill> m_aiUserSkills;
    QString m_aiUserSkillsState = QStringLiteral("idle");
    QString m_aiUserSkillsError;
    quint64 m_aiUserSkillsRequestGeneration = 0;
    bool m_openAiUserSkillsAfterReload = false;
    quint64 m_aiModelsRequestGeneration = 0;
    quint64 m_aiSubscriptionUsageGeneration = 0;
    bool m_aiModelsLoading = false;
    bool m_aiSubscriptionUsageLoading = false;
    QString m_aiChatGptAccountId;
    QString m_aiChatGptAuthError;
    QUrl m_aiChatGptDeviceVerificationUrl;
    QString m_aiChatGptDeviceUserCode;
    QString m_aiSubscriptionUsageError;
    std::optional<ai::OpenAiSubscriptionUsageSnapshot> m_aiSubscriptionUsage;
    std::size_t m_aiModelRefreshObservedTabCount = 0;
    ai::AiContextBroker m_aiContextBroker;
    ai::AiCommandTracker m_aiCommandTracker;
    ai::AiActionToolDispatcher m_aiActionToolDispatcher;
    ai::AiReadToolDispatcher m_aiReadToolDispatcher;
    ai::AiToolDispatchLedger m_mcpDispatchLedger;
    std::vector<std::unique_ptr<TerminalTab>> m_tabs;
    std::vector<std::unique_ptr<TerminalTab>> m_closingTabs;
    QThreadPool m_historyWorker;
    QVariantList m_presentedTerminalHistory;
    QList<terminal::LocalShellProfile> m_localShellProfiles;
    std::deque<ClosedTerminalDescription> m_closedTerminalTabs;
    std::vector<std::unique_ptr<sftp::SftpSession>> m_stoppingSftpSessions;
    QSet<QString> m_pinnedTerminalWorkspaceIds;
    QString m_activeTabId;
    QString m_focusedTabId;
    QString m_hostKeyTabId;
    QString m_hostKeyEndpoint;
    QString m_hostKeyAlgorithm;
    QString m_hostKeyFingerprint;
    bool m_hostKeyPromptVisible = false;
    bool m_hostKeyChangedWarning = false;
    bool m_hostKeyForSftp = false;
    bool m_shutdownStarted = false;
    bool m_openSshImportRunning = false;
    bool m_terminalTelemetryVisible = false;
    bool m_terminalTabsChangePending = false;
    bool m_multilinePasteSuppressedForRun = false;
    qint64 m_nextTerminalNotificationMs = 0;
    QTimer m_scriptExecutionTimer;
    QString m_hostKeyTransferTaskId;
    QString m_hostKeyForwardingRuleId;
};

} // namespace ztermy
