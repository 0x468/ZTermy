pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: pane

    required property var controller
    property var activeTab: null
    signal browseHostsRequested
    signal terminalRequested

    property string connectionError: ""
    readonly property var fileConnection: rightEndpoint.connection
    readonly property var savedHosts: controller.hostProfiles
    readonly property var connectedSshTabs: controller.terminalTabs.filter(tab => tab.kind === "ssh" && tab.running)
    readonly property bool remoteAvailable: activeTab !== null && activeTab.kind === "ssh" && activeTab.running

    function ensureRemoteBrowser() {
        if (!visible || !remoteAvailable || fileConnection)
            return;
        controller.ensureSftpBrowser();
    }

    function openFromTerminal(sessionId, label) {
        rightEndpoint.openEndpoint(sessionId, true, label);
    }

    function queueTransfer(localSources, localTarget) {
        const queued = controller.enqueueSftpWorkspaceTransfer(fileConnection, localSources, localTarget);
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
        property var connection: null
        property string selectedProfileId: ""
        property string terminalLabel: ""
        property string error: ""
        readonly property Item focusItem: picker

        function reset() {
            const previous = connection;
            connection = null;
            selectedProfileId = "";
            terminalLabel = "";
            error = "";
            previous?.close();
            picker.currentIndex = 0;
            workspace.connectionError = "";
            workspace.ensureRemoteBrowser();
        }

        function openEndpoint(id, fromTerminal, label) {
            const next = workspace.controller.openSftpBrowsePane(id, fromTerminal);
            if (!next) {
                error = workspace.controller.credentialOperationError || qsTranslate("ztermy::AppController", "The SFTP connection failed.");
                picker.currentIndex = Math.max(0, picker.indexOfValue(terminalLabel ? "@handoff" : selectedProfileId));
                return;
            }
            const previous = connection;
            connection = next;
            selectedProfileId = fromTerminal ? "" : id;
            terminalLabel = fromTerminal ? label : "";
            error = "";
            workspace.connectionError = "";
            picker.currentIndex = Math.max(0, picker.indexOfValue(terminalLabel ? "@handoff" : selectedProfileId));
            previous?.close();
        }

        Component.onDestruction: connection?.close()

        AppComboBox {
            id: picker

            objectName: endpoint.selectorName
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            model: (endpoint.terminalLabel ? ["", "@handoff"] : [""]).concat(endpoint.workspace.savedHosts.map(host => host.id))
            displayTextModel: (endpoint.terminalLabel ? [endpoint.defaultLabel, endpoint.terminalLabel] : [endpoint.defaultLabel]).concat(endpoint.workspace.savedHosts.map(host => host.name + " · " + host.host))
            accessibleName: endpoint.accessibleName
            currentIndex: Math.max(0, indexOfValue(endpoint.selectedProfileId))
            onActivated: index => {
                if (index === 0)
                    endpoint.reset();
                else if (valueAt(index) !== "@handoff")
                    endpoint.openEndpoint(valueAt(index), false, "");
            }
        }

        AppIconButton {
            label: qsTr("Disconnect")
            iconName: "close"
            visible: !!endpoint.connection
            onClicked: endpoint.reset()
        }
    }

    color: Theme.contentBackground
    onVisibleChanged: Qt.callLater(ensureRemoteBrowser)
    onActiveTabChanged: Qt.callLater(ensureRemoteBrowser)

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
                    }
                    StatusMessage {
                        Layout.fillWidth: true
                        visible: leftEndpoint.error.length > 0
                        kind: "error"
                        text: leftEndpoint.error
                    }
                    LocalFilesPane {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        visible: !leftEndpoint.connection
                        controller: pane.controller
                        canUpload: !!pane.fileConnection && pane.fileConnection.status === "Ready" && !pane.controller.localFiles.busy
                        onUploadRequested: path => pane.queueTransfer([path], "")
                        onInsertRequested: path => {
                            if (pane.controller.insertLocalFilePath(path))
                                pane.terminalRequested();
                        }
                    }
                    Loader {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        active: !!leftEndpoint.connection
                        visible: active
                        sourceComponent: SftpWorkspaceRemotePane {
                            connection: leftEndpoint.connection
                            focusRestoreItem: leftEndpoint.focusItem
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
                        defaultLabel: qsTr("Current SSH terminal")
                    }
                    AppComboBox {
                        Layout.fillWidth: true
                        visible: !pane.fileConnection && pane.connectedSshTabs.length > 0
                        model: pane.connectedSshTabs.map(tab => tab.id)
                        displayTextModel: pane.connectedSshTabs.map(tab => tab.title + " · " + tab.identity)
                        accessibleName: qsTr("SFTP terminal session")
                        currentIndex: Math.max(0, model.indexOf(pane.controller.activeTerminalTabId))
                        onActivated: index => {
                            pane.controller.activateTerminalTab(model[index]);
                            Qt.callLater(pane.ensureRemoteBrowser);
                        }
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
                        active: pane.remoteAvailable && !pane.fileConnection
                        visible: active
                        sourceComponent: SftpBrowser {
                            controller: pane.controller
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
                            canDownload: !leftEndpoint.connection && !pane.controller.localFiles.busy && pane.controller.localFiles.path.length > 0
                            onDownloadRequested: pane.queueTransfer([], pane.controller.localFiles.path)
                            canCopyToOtherPane: leftEndpoint.connection?.status === "Ready"
                            onCopyToOtherPaneRequested: path => pane.queueRemoteCopy(rightEndpoint.connection, leftEndpoint.connection, path)
                            onCopyBatchToOtherPaneRequested: paths => pane.queueRemoteBatch(rightEndpoint.connection, leftEndpoint.connection, paths)
                        }
                    }

                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        visible: !pane.remoteAvailable && !pane.fileConnection

                        StatePanel {
                            anchors.centerIn: parent
                            width: Math.min(420, parent.width - 12)
                            kind: "empty"
                            centered: true
                            heading: qsTr("Select a saved host")
                        }
                    }
                }
            }
        }
    }
}
