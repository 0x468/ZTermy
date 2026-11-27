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
    property var fileDrag: null
    property var fileDropTarget: null
    readonly property var fileConnection: rightSide.activePage?.connection ?? null
    readonly property var savedHosts: controller.hostProfiles

    function openFromTerminal(sessionId, label) {
        rightSide.activePage?.openEndpoint(sessionId, true, label);
    }

    function queueRemoteCopy(source, target, path) {
        const queued = controller.enqueueSftpWorkspaceRemoteCopy(source, target, path);
        connectionError = queued ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
    }

    function queueBatch(source, target, fromDirectory, toDirectory, paths, preferPacked) {
        const queued = preferPacked === true ? controller.enqueueSftpWorkspaceBatch(source, target, fromDirectory, toDirectory, paths, true) : controller.enqueueSftpWorkspaceBatch(source, target, fromDirectory, toDirectory, paths);
        connectionError = queued ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
    }

    function queueExternalFiles(endpoint, directory, urls) {
        const queued = controller.enqueueSftpExternalFiles(endpoint, directory, urls);
        connectionError = queued ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
        return queued;
    }

    function queueDuplicate(endpoint, paths) {
        connectionError = controller.enqueueSftpDuplicate(endpoint, paths) ? "" : qsTranslate("ztermy::AppController", "The SFTP transfer could not be queued.");
    }

    function queueClipboardCopy(source, target, from, to, paths) {
        return source === target && from === to ? controller.enqueueSftpDuplicate(source, paths) : controller.enqueueSftpWorkspaceBatch(source, target, from, to, paths);
    }

    function beginFileDrag(page, paths) {
        fileDrag = {
            page,
            endpoint: page.transferEndpoint,
            directory: page.browserPath,
            paths: Array.from(paths)
        };
    }

    function updateFileDrag(page, position) {
        if (fileDrag?.page !== page)
            return;
        const destination = page.otherPage;
        const directory = destination?.dropDirectoryAt(position) ?? "";
        fileDropTarget = directory ? {
            page: destination,
            endpoint: destination.transferEndpoint,
            directory
        } : null;
    }

    function endFileDrag(page, position, canceled) {
        if (fileDrag?.page !== page)
            return;
        if (!canceled)
            updateFileDrag(page, position);
        const source = fileDrag;
        const destination = fileDropTarget;
        fileDrag = null;
        fileDropTarget = null;
        if (canceled || !destination || !page.visible || source.endpoint !== page.transferEndpoint)
            return;
        queueBatch(source.endpoint, destination.endpoint, source.directory, destination.directory, source.paths);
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

        function changeFilenameEncoding(encoding) {
            const previous = connection;
            const next = workspace.controller.reopenSftpBrowsePane(previous, encoding);
            if (!next) {
                error = workspace.controller.credentialOperationError || qsTranslate("ztermy::AppController", "The SFTP connection failed.");
                return;
            }
            connection = next;
            error = "";
            workspace.connectionError = "";
            previous.close();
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

    component BrowserPage: ColumnLayout {
        id: page

        required property var side
        readonly property var connection: endpoint.connection
        readonly property var localBrowser: endpoint.localBrowser
        readonly property bool localReady: endpoint.localReady
        readonly property var otherPage: side.opposite.activePage
        readonly property var transferEndpoint: connection?.status === "Ready" ? connection : localReady ? localBrowser : null
        readonly property string dropHighlightPath: side.workspace.fileDropTarget?.page === page ? side.workspace.fileDropTarget.directory : ""
        readonly property string browserPath: endpoint.connection?.path ?? (endpoint.showingLocal ? endpoint.localBrowser?.path ?? "" : "")
        readonly property string tabLabel: browserPath.split("/").filter(part => part.length > 0).pop() || endpoint.selectedLabel || (endpoint.showingLocal ? qsTr("Local files") : qsTr("SFTP files"))
        readonly property string tabToolTip: [endpoint.selectedLabel, browserPath].filter(part => part.length > 0).join("\n") || tabLabel

        function openEndpoint(sessionId, fromTerminal, label) {
            endpoint.openEndpoint(sessionId, fromTerminal, label);
        }

        function focusPath() {
            if (!visible)
                return false;
            if (connection)
                return (remoteBrowser.item as SftpWorkspaceRemotePane)?.focusPath() ?? false;
            return (localView.item as LocalFilesPane)?.focusPath() ?? false;
        }

        function queueSelection(paths, preferPacked) {
            const other = otherPage;
            if (visible && other)
                side.workspace.queueBatch(connection ?? localBrowser, other.connection ?? other.localBrowser, browserPath, other.browserPath, paths, preferPacked);
        }

        function dropDirectoryAt(position) {
            if (!visible || !transferEndpoint)
                return "";
            if (connection)
                return (remoteBrowser.item as SftpWorkspaceRemotePane)?.dropDirectoryAt(position) ?? "";
            return (localView.item as LocalFilesPane)?.dropDirectoryAt(position) ?? "";
        }

        function beginFileDrag(paths) {
            side.workspace.beginFileDrag(page, paths);
        }

        function updateFileDrag(position) {
            side.workspace.updateFileDrag(page, position);
        }

        function endFileDrag(position, canceled) {
            side.workspace.endFileDrag(page, position, canceled);
        }

        spacing: 6

        EndpointPicker {
            id: endpoint

            Layout.fillWidth: true
            workspace: page.side.workspace
            selectorName: page.side.leading ? "sftpWorkspaceLeftEndpoint" : "sftpSavedHostPicker"
            accessibleName: page.side.leading ? qsTr("Left file endpoint") : qsTr("Right file endpoint")
            defaultLabel: page.side.leading ? qsTr("Local files") : qsTr("Select a file endpoint")
            defaultLocal: page.side.leading
        }

        StatusMessage {
            Layout.fillWidth: true
            visible: endpoint.error.length > 0
            kind: "error"
            text: endpoint.error
        }

        Loader {
            id: localView

            Layout.fillWidth: true
            Layout.fillHeight: true
            active: !!endpoint.localBrowser
            visible: endpoint.showingLocal
            sourceComponent: LocalFilesPane {
                objectName: page.side.leading ? "sftpWorkspaceLeftLocalFiles" : "sftpWorkspaceRightLocalFiles"
                fileBrowser: endpoint.localBrowser
                workspacePage: page
                canUpload: endpoint.localReady && page.otherPage?.connection?.status === "Ready"
                canCopyLocally: endpoint.localReady && (page.otherPage?.localReady ?? false) && endpoint.localBrowser.path !== page.otherPage.localBrowser.path
                canDuplicate: endpoint.localReady
                enqueueExternalFiles: (owner, directory, urls) => page.visible && page.side.workspace.queueExternalFiles(owner, directory, urls)
                enqueueClipboardCopy: (source, from, directory, paths) => page.visible && page.side.workspace.queueClipboardCopy(source, endpoint.localBrowser, from, directory, paths)
                onUploadRequested: paths => page.queueSelection(paths)
                onCopyRequested: paths => page.queueSelection(paths)
                onCopyPathTextRequested: paths => page.side.workspace.controller.copySftpPaths(paths, true)
                onDuplicateRequested: paths => page.side.workspace.queueDuplicate(endpoint.localBrowser, paths)
                onInsertRequested: path => {
                    if (page.visible && page.side.workspace.controller.insertLocalFilePath(path))
                        page.side.workspace.terminalRequested();
                }
            }
        }

        Loader {
            id: remoteBrowser

            Layout.fillWidth: true
            Layout.fillHeight: true
            active: !!endpoint.connection
            visible: active
            sourceComponent: SftpWorkspaceRemotePane {
                objectName: page.side.leading ? "sftpWorkspaceLeftRemoteFiles" : "sftpWorkspaceRightRemoteFiles"
                connection: endpoint.connection
                workspacePage: page
                focusRestoreItem: endpoint.focusItem
                enqueueExternalUpload: (urls, directory) => page.visible && page.side.workspace.queueExternalFiles(endpoint.connection, directory, urls)
                enqueueClipboardCopy: (source, from, directory, paths) => page.visible && page.side.workspace.queueClipboardCopy(source, endpoint.connection, from, directory, paths)
                canDownload: page.otherPage?.localReady ?? false
                canCopyToOtherPane: page.otherPage?.connection?.status === "Ready"
                onDownloadRequested: paths => page.queueSelection(paths)
                onFilenameEncodingRequested: encoding => endpoint.changeFilenameEncoding(encoding)
                onPackedDownloadRequested: paths => page.queueSelection(paths, true)
                onDuplicateRequested: paths => page.side.workspace.queueDuplicate(endpoint.connection, paths)
                onCopyToOtherPaneRequested: path => {
                    if (page.visible)
                        page.side.workspace.queueRemoteCopy(endpoint.connection, page.otherPage?.connection, path);
                }
                onCopyBatchToOtherPaneRequested: paths => page.queueSelection(paths)
                onCopyPathTextRequested: paths => page.side.workspace.controller.copySftpPaths(paths, false)
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !endpoint.connection && !endpoint.showingLocal

            StatePanel {
                anchors.centerIn: parent
                width: Math.min(420, parent.width - 12)
                kind: "empty"
                centered: true
                heading: qsTr("Select a file endpoint")
            }
        }
    }

    component BrowserSide: Rectangle {
        id: browserSide

        required property var workspace
        required property var opposite
        property bool leading: false
        property int nextTabKey: 0
        property int activeTabKey: 0
        readonly property int tabCount: tabs.count
        readonly property int activeIndex: indexForKey(activeTabKey, tabs.count)
        readonly property var activePage: pageItems.itemAt(indexForKey(activeTabKey, pageItems.count))

        function indexForKey(key, count) {
            for (let i = 0; i < Math.min(count, tabs.count); ++i) {
                if (tabs.get(i).tabKey === key)
                    return i;
            }
            return -1;
        }

        function selectTab(index) {
            activeTabKey = tabs.get(index).tabKey;
        }

        function addTab() {
            const key = ++nextTabKey;
            tabs.append({
                tabKey: key
            });
            activeTabKey = key;
        }

        function closeTab(index) {
            const closingActive = index === activeIndex;
            tabs.remove(index);
            if (tabs.count === 0)
                addTab();
            else if (closingActive)
                selectTab(Math.min(index, tabs.count - 1));
        }

        function revealActiveTab() {
            const button = tabButtons.itemAt(activeIndex);
            if (!button)
                return;
            if (button.x < tabStrip.contentX)
                tabStrip.contentX = button.x;
            else if (button.x + button.width > tabStrip.contentX + tabStrip.width)
                tabStrip.contentX = Math.max(0, button.x + button.width - tabStrip.width);
        }

        onActiveIndexChanged: Qt.callLater(revealActiveTab)
        Keys.onPressed: event => {
            if (event.key === Qt.Key_L && event.modifiers === Qt.ControlModifier && activePage?.focusPath())
                event.accepted = true;
        }
        Component.onCompleted: addTab()
        color: Theme.raisedBackground
        border.color: Theme.border
        radius: Theme.radiusPanel

        ListModel {
            id: tabs
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 8
            spacing: 6

            RowLayout {
                Layout.fillWidth: true
                spacing: 4

                Flickable {
                    id: tabStrip

                    objectName: "sftpFileTabStrip"
                    Layout.fillWidth: true
                    Layout.preferredHeight: tabRow.implicitHeight
                    flickableDirection: Flickable.HorizontalFlick
                    boundsBehavior: Flickable.StopAtBounds
                    contentWidth: tabRow.implicitWidth
                    clip: true

                    Row {
                        id: tabRow

                        onImplicitWidthChanged: Qt.callLater(browserSide.revealActiveTab)

                        Repeater {
                            id: tabButtons

                            model: tabs

                            delegate: Row {
                                id: tab
                                required property int index
                                required property int tabKey
                                readonly property BrowserPage filePage: pageItems.count > index ? pageItems.itemAt(index) as BrowserPage : null

                                TitleTab {
                                    width: 136
                                    title: tab.filePage?.tabLabel ?? ""
                                    toolTip: tab.filePage?.tabToolTip ?? ""
                                    selected: tab.tabKey === browserSide.activeTabKey
                                    onActivated: browserSide.selectTab(tab.index)
                                }

                                AppIconButton {
                                    anchors.verticalCenter: parent.verticalCenter
                                    objectName: "sftpCloseFileTab" + tab.index
                                    label: qsTr("Close file tab")
                                    iconName: "close"
                                    onClicked: browserSide.closeTab(tab.index)
                                }
                            }
                        }
                    }
                }

                AppIconButton {
                    objectName: "sftpNewFileTab"
                    label: qsTr("New file tab")
                    iconName: "plus"
                    onClicked: browserSide.addTab()
                }
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: browserSide.activeIndex

                Repeater {
                    id: pageItems
                    model: tabs

                    delegate: BrowserPage {
                        side: browserSide
                    }
                }
            }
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
            leadingPane: leftSide
            trailingPane: rightSide
            onRatioEdited: value => ratio = value

            BrowserSide {
                id: leftSide

                objectName: "sftpWorkspaceLeftSide"
                SplitView.minimumWidth: 280
                workspace: pane
                opposite: rightSide
                leading: true
            }

            BrowserSide {
                id: rightSide

                objectName: "sftpWorkspaceRightSide"
                SplitView.minimumWidth: 280
                SplitView.fillWidth: true
                workspace: pane
                opposite: leftSide
            }
        }
    }
}
