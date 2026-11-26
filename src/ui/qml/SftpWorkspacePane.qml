pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: pane

    required property var controller
    signal browseHostsRequested
    signal terminalRequested

    property string connectionError: ""
    readonly property var fileConnection: rightEndpoint.connection
    readonly property var savedHosts: controller.hostProfiles

    function openFromTerminal(sessionId, label) {
        rightEndpoint.openEndpoint(sessionId, true, label);
    }

    function queueTransfer(connection, localBrowser, localSources) {
        const queued = controller.enqueueSftpWorkspaceTransfer(connection, localBrowser, localSources);
        connectionError = queued ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
    }

    function queueRemoteCopy(source, target, path) {
        const queued = controller.enqueueSftpWorkspaceRemoteCopy(source, target, path);
        connectionError = queued ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
    }

    function queueRemoteBatch(source, target, paths) {
        const queued = controller.enqueueSftpWorkspaceRemoteBatch(source, target, paths);
        connectionError = queued ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
    }

    component EndpointPicker: RowLayout {
        id: endpoint

        required property var workspace
        required property string selectorName
        required property string accessibleName
        required property string defaultLabel
        property bool defaultLocal: false
        property bool explicitLocal: false
        property var localBrowser: null
        property var connection: null
        property string selectedKey: ""
        property string selectedLabel: ""
        property string error: ""
        readonly property Item focusItem: picker
        readonly property bool showingLocal: !connection && (defaultLocal || explicitLocal)
        readonly property bool localReady: showingLocal && !!localBrowser && !localBrowser.busy && !localBrowser.error && !!localBrowser.path
        readonly property var options: {
            const rows = [
                {
                    key: "",
                    label: defaultLabel
                }
            ];
            for (const host of workspace.savedHosts)
                rows.push({
                    key: host.id,
                    label: host.name + " · " + host.host,
                    sourceId: host.id
                });
            if (!defaultLocal)
                rows.push({
                    key: "@local",
                    label: qsTr("Local files")
                });
            for (const tab of workspace.controller.sftpTerminalSources) {
                const label = !tab.identity || tab.title === tab.identity ? tab.title : tab.title + " · " + tab.identity;
                rows.push({
                    key: "@terminal:" + tab.sessionId,
                    label,
                    sourceId: tab.sessionId,
                    fromTerminal: true
                });
            }
            if (connection && !rows.some(row => row.key === selectedKey))
                rows.push({
                    key: selectedKey,
                    label: selectedLabel
                });
            return rows;
        }

        function ensureLocalBrowser() {
            if (workspace && showingLocal && !localBrowser)
                localBrowser = workspace.controller.createSftpLocalPane(endpoint);
        }

        function syncSelection() {
            picker.currentIndex = Qt.binding(() => Math.max(0, picker.indexOfValue(endpoint.selectedKey)));
        }

        function reset(useLocal) {
            explicitLocal = useLocal;
            const previous = connection;
            connection = null;
            selectedKey = useLocal ? "@local" : "";
            selectedLabel = "";
            error = "";
            previous?.close();
            syncSelection();
            workspace.connectionError = "";
        }

        function openEndpoint(id, fromTerminal, label) {
            const key = fromTerminal ? "@terminal:" + id : id;
            if (connection && key === selectedKey)
                return;
            const next = workspace.controller.openSftpBrowsePane(id, fromTerminal);
            if (!next) {
                error = workspace.controller.credentialOperationError || qsTranslate("ztermy::AppController", "The SFTP connection failed.");
                syncSelection();
                return;
            }
            const previous = connection;
            connection = next;
            explicitLocal = false;
            selectedKey = key;
            selectedLabel = label;
            error = "";
            workspace.connectionError = "";
            syncSelection();
            previous?.close();
        }

        onShowingLocalChanged: ensureLocalBrowser()
        Component.onCompleted: ensureLocalBrowser()
        Component.onDestruction: connection?.close()

        AppComboBox {
            id: picker

            objectName: endpoint.selectorName
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            model: endpoint.options.map(row => row.key)
            displayTextModel: endpoint.options.map(row => row.label)
            accessibleName: endpoint.accessibleName
            currentIndex: Math.max(0, indexOfValue(endpoint.selectedKey))
            onActivated: index => {
                const row = endpoint.options[index];
                if (row.key === "")
                    endpoint.reset(false);
                else if (row.key === "@local")
                    endpoint.reset(true);
                else if (row.sourceId)
                    endpoint.openEndpoint(row.sourceId, !!row.fromTerminal, row.label);
            }
        }

        AppIconButton {
            label: qsTr("Disconnect")
            iconName: "close"
            visible: !!endpoint.connection
            onClicked: endpoint.reset(false)
        }
    }

    color: Theme.contentBackground

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 10

            Text {
                text: qsTr("SFTP files")
                color: Theme.text
                font.family: Theme.uiFont
                font.pixelSize: 20
                font.weight: Font.Bold
            }

            Item {
                Layout.fillWidth: true
            }

            ActionButton {
                text: qsTr("Browse hosts")
                iconName: "hosts"
                onClicked: pane.browseHostsRequested()
            }
        }

        StatusMessage {
            Layout.fillWidth: true
            visible: pane.connectionError.length > 0
            kind: "error"
            text: pane.connectionError
        }

        AppSplitView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            orientation: Qt.Horizontal
            leadingPane: localPane
            trailingPane: remotePane
            onRatioEdited: value => ratio = value

            Rectangle {
                id: localPane
                SplitView.minimumWidth: 280
                color: Theme.raisedBackground
                border.color: Theme.border
                radius: Theme.radiusPanel

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 8
                    spacing: 6

                    EndpointPicker {
                        id: leftEndpoint

                        Layout.fillWidth: true
                        workspace: pane
                        selectorName: "sftpWorkspaceLeftEndpoint"
                        accessibleName: qsTr("Left file endpoint")
                        defaultLabel: qsTr("Local files")
                        defaultLocal: true
                    }
                    StatusMessage {
                        Layout.fillWidth: true
                        visible: leftEndpoint.error.length > 0
                        kind: "error"
                        text: leftEndpoint.error
                    }
                    Loader {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: !!leftEndpoint.localBrowser
                        visible: leftEndpoint.showingLocal
                        sourceComponent: LocalFilesPane {
                            objectName: "sftpWorkspaceLeftLocalFiles"
                            fileBrowser: leftEndpoint.localBrowser
                            canUpload: leftEndpoint.localReady && rightEndpoint.connection?.status === "Ready"
                            onUploadRequested: path => pane.queueTransfer(rightEndpoint.connection, leftEndpoint.localBrowser, [path])
                            onInsertRequested: path => {
                                if (pane.controller.insertLocalFilePath(path))
                                    pane.terminalRequested();
                            }
                        }
                    }
                    Loader {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: !!leftEndpoint.connection
                        visible: active
                        sourceComponent: SftpWorkspaceRemotePane {
                            objectName: "sftpWorkspaceLeftRemoteFiles"
                            connection: leftEndpoint.connection
                            focusRestoreItem: leftEndpoint.focusItem
                            canDownload: rightEndpoint.localReady
                            onDownloadRequested: pane.queueTransfer(leftEndpoint.connection, rightEndpoint.localBrowser, [])
                            canCopyToOtherPane: rightEndpoint.connection?.status === "Ready"
                            onCopyToOtherPaneRequested: path => pane.queueRemoteCopy(leftEndpoint.connection, rightEndpoint.connection, path)
                            onCopyBatchToOtherPaneRequested: paths => pane.queueRemoteBatch(leftEndpoint.connection, rightEndpoint.connection, paths)
                        }
                    }
                }
            }

            Rectangle {
                id: remotePane
                SplitView.minimumWidth: 280
                SplitView.fillWidth: true
                color: Theme.raisedBackground
                border.color: Theme.border
                radius: Theme.radiusPanel

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 8
                    spacing: 6

                    EndpointPicker {
                        id: rightEndpoint

                        Layout.fillWidth: true
                        workspace: pane
                        selectorName: "sftpSavedHostPicker"
                        accessibleName: qsTr("Right file endpoint")
                        defaultLabel: qsTr("Select a file endpoint")
                    }
                    StatusMessage {
                        Layout.fillWidth: true
                        visible: rightEndpoint.error.length > 0
                        kind: "error"
                        text: rightEndpoint.error
                    }
                    Loader {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: !!rightEndpoint.localBrowser
                        visible: rightEndpoint.showingLocal
                        sourceComponent: LocalFilesPane {
                            objectName: "sftpWorkspaceRightLocalFiles"
                            fileBrowser: rightEndpoint.localBrowser
                            canUpload: rightEndpoint.localReady && leftEndpoint.connection?.status === "Ready"
                            onUploadRequested: path => pane.queueTransfer(leftEndpoint.connection, rightEndpoint.localBrowser, [path])
                            onInsertRequested: path => {
                                if (pane.controller.insertLocalFilePath(path))
                                    pane.terminalRequested();
                            }
                        }
                    }
                    Loader {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: !!pane.fileConnection
                        visible: active
                        sourceComponent: SftpWorkspaceRemotePane {
                            connection: pane.fileConnection
                            focusRestoreItem: rightEndpoint.focusItem
                            canDownload: leftEndpoint.localReady
                            onDownloadRequested: pane.queueTransfer(rightEndpoint.connection, leftEndpoint.localBrowser, [])
                            canCopyToOtherPane: leftEndpoint.connection?.status === "Ready"
                            onCopyToOtherPaneRequested: path => pane.queueRemoteCopy(rightEndpoint.connection, leftEndpoint.connection, path)
                            onCopyBatchToOtherPaneRequested: paths => pane.queueRemoteBatch(rightEndpoint.connection, leftEndpoint.connection, paths)
                        }
                    }

                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        visible: !pane.fileConnection && !rightEndpoint.showingLocal

                        StatePanel {
                            anchors.centerIn: parent
                            width: Math.min(420, parent.width - 12)
                            kind: "empty"
                            centered: true
                            heading: qsTr("Select a file endpoint")
                        }
                    }
                }
            }
        }
    }
}
