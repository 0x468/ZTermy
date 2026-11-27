pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: pane

    required property var connection
    property var workspacePage: null
    property var enqueueExternalUpload: null
    property var enqueueClipboardCopy: null
    property string endpointLabel: ""
    property Item focusRestoreItem: null
    property bool canDownload: false
    property bool canCopyToOtherPane: false
    property bool filterVisible: false
    property bool compactRows: false
    property string selectionAnchorPath: ""
    property int selectionAnchorRow: -1
    property string uploadError: ""
    readonly property bool wideList: width >= 480
    readonly property bool showOwnershipColumns: width >= 580
    signal downloadRequested(var paths)
    signal packedDownloadRequested(var paths)
    signal duplicateRequested(var paths)
    signal copyToOtherPaneRequested(string path)
    signal copyBatchToOtherPaneRequested(var paths)
    signal copyPathTextRequested(var paths)
    signal filenameEncodingRequested(string encoding)
    readonly property var directoryModel: connection ? connection.directoryModel : null

    function dropDirectoryAt(position) {
        return uploadDirectoryAt(fileList.mapFromItem(null, position));
    }

    function requestClipboardUpload(target) {
        return clipboardUpload.requestPaste(target || clipboardUpload.targetForSelection(directoryModel, fileList.currentIndex), endpointLabel);
    }

    function pickLocalUpload(folder, destination) {
        uploadPicker.pick(folder, destination);
    }

    function uploadDirectoryAt(point) {
        if (!fileList.contains(point))
            return "";
        const content = fileList.mapToItem(fileList.contentItem, point);
        const entry = directoryModel.entry(fileList.indexAt(content.x, content.y));
        return entry?.name === ".." ? "" : entry?.entryType === "directory" ? entry.remotePath : connection.path;
    }
    readonly property string status: connection ? connection.status : ""
    readonly property bool treeView: directoryModel?.viewMode === "tree"
    readonly property bool canNavigate: status === "Ready" || status === "DirectoryError"
    readonly property bool canChangeFiles: status === "Ready" && !connection.mutationPending
    readonly property bool canPickLocalUpload: visible && status === "Ready" && !!enqueueExternalUpload

    SftpLocalUploadPicker {
        id: uploadPicker

        objectName: "sftpWorkspaceNativeUpload"
        session: pane.connection
        directory: pane.connection?.path ?? ""
        ready: pane.canPickLocalUpload
        enqueue: (_, target, urls) => {
            const submit = pane.enqueueExternalUpload;
            return submit(urls, target);
        }
        onStarted: pane.uploadError = ""
        onFailed: pane.uploadError = qsTranslate("SftpClipboardUploadDialog", "Could not queue the upload.")
    }

    function parentPath(path) {
        return path.slice(0, Math.max(1, path.lastIndexOf("/")));
    }

    function focusPath() {
        if (!canNavigate || trustPrompt.hostKeyPromptVisible)
            return false;
        return pathBar.focusPath();
    }

    function rememberAnchor(index, path) {
        selectionAnchorRow = index;
        selectionAnchorPath = path;
    }

    function selectRow(index, path, modifiers) {
        fileList.currentIndex = index;
        const entry = directoryModel.entry(index);
        if (!entry || entry.name === "..")
            return;
        if (modifiers & Qt.ShiftModifier) {
            // A sort, filter or refresh may have moved the previous anchor.
            const anchor = directoryModel.entry(selectionAnchorRow)?.remotePath === selectionAnchorPath ? selectionAnchorRow : index;
            directoryModel.selectRange(anchor, index, !(modifiers & Qt.ControlModifier));
            if (anchor === index)
                rememberAnchor(index, path);
        } else {
            if (modifiers & Qt.ControlModifier)
                directoryModel.setSelected(index, !entry.selected);
            else
                directoryModel.selectRange(index, index, true);
            rememberAnchor(index, path);
        }
    }

    QtObject {
        id: trustPrompt

        property bool hostKeyPromptVisible: false
        property bool hostKeyChangedWarning: false
        property string hostKeyEndpoint: ""
        property string hostKeyAlgorithm: ""
        property string hostKeyFingerprint: ""
        property var promptConnection: null

        function presentFingerprint(endpoint, algorithm, fingerprint, changed) {
            promptConnection = pane.connection;
            hostKeyEndpoint = endpoint;
            hostKeyAlgorithm = algorithm;
            hostKeyFingerprint = fingerprint;
            hostKeyChangedWarning = changed;
            hostKeyPromptVisible = true;
        }

        function acceptHostKey(remember) {
            const connection = promptConnection;
            promptConnection = null;
            hostKeyPromptVisible = false;
            if (connection)
                connection.confirmHostKey(remember);
        }

        function rejectHostKey() {
            const connection = promptConnection;
            promptConnection = null;
            hostKeyPromptVisible = false;
            if (connection)
                connection.rejectHostKey();
        }
    }

    onConnectionChanged: {
        trustPrompt.promptConnection = null;
        trustPrompt.hostKeyPromptVisible = false;
        entryMenu.close();
        namePopup.close();
        movePopup.close();
        deleteDialog.close();
        viewMenu.close();
        bookmarksMenu.close();
        recentMenu.close();
        filterVisible = false;
        rememberAnchor(-1, "");
    }

    onVisibleChanged: {
        if (!visible) {
            movePopup.close();
            bookmarksMenu.close();
            recentMenu.close();
        }
    }

    function toggleFilter() {
        filterVisible = !filterVisible;
        if (filterVisible) {
            filterField.text = directoryModel.filterText;
            filterField.forceActiveFocus();
        } else {
            directoryModel.filterText = "";
            searchButton.forceActiveFocus();
        }
    }

    function formatSize(bytes) {
        if (bytes < 1024)
            return qsTranslate("SftpBrowser", "%1 B").arg(bytes);
        if (bytes < 1024 * 1024)
            return qsTranslate("SftpBrowser", "%1 KB").arg((bytes / 1024).toFixed(1));
        if (bytes < 1024 * 1024 * 1024)
            return qsTranslate("SftpBrowser", "%1 MB").arg((bytes / (1024 * 1024)).toFixed(1));
        return qsTranslate("SftpBrowser", "%1 GB").arg((bytes / (1024 * 1024 * 1024)).toFixed(1));
    }

    Connections {
        target: pane.connection
        function onHostKeyConfirmationRequired(endpoint, algorithm, fingerprint) {
            trustPrompt.presentFingerprint(endpoint, algorithm, fingerprint, false);
        }
        function onHostKeyChanged(endpoint, algorithm, fingerprint) {
            trustPrompt.presentFingerprint(endpoint, algorithm, fingerprint, true);
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 6

        Text {
            Layout.fillWidth: true
            visible: text.length > 0
            text: pane.endpointLabel
            color: Theme.textSoft
            font.family: Theme.uiFont
            font.pixelSize: Theme.textCompact
            elide: Text.ElideRight
        }

        RowLayout {
            Layout.fillWidth: true

            AppIconButton {
                label: qsTranslate("SftpBrowser", "Previous folder")
                iconName: "chevron-left"
                enabled: pane.canNavigate && pane.directoryModel.canGoBack
                onClicked: pane.directoryModel.goBack()
            }
            AppIconButton {
                label: qsTranslate("SftpBrowser", "Next folder")
                iconName: "chevron-right"
                enabled: pane.canNavigate && pane.directoryModel.canGoForward
                onClicked: pane.directoryModel.goForward()
            }
            AppIconButton {
                label: qsTranslate("SftpBrowser", "Home folder")
                iconName: "home"
                enabled: pane.canNavigate && pane.connection.homePath.length > 0
                onClicked: pane.connection.navigate(pane.connection.homePath)
            }
            SftpPathBar {
                id: pathBar

                Layout.fillWidth: true
                path: pane.connection?.path ?? ""
                inputObjectName: "sftpWorkspaceRemotePath"
                inputLabel: qsTranslate("SftpBrowser", "Remote path")
                enabled: pane.canNavigate
                onNavigate: value => pane.connection.navigate(value)
                onEditingCancelled: fileList.forceActiveFocus(Qt.ShortcutFocusReason)
            }
            AppIconButton {
                id: bookmarkButton

                objectName: "sftpWorkspaceBookmark"
                label: qsTranslate("SftpBrowser", "Manage bookmark for current path")
                iconName: "bookmark"
                visible: pane.connection?.placesAvailable ?? false
                selected: pane.connection?.bookmarkedPaths?.includes(pane.connection.path) ?? false
                enabled: pane.canNavigate && (pane.status === "Ready" || pane.connection.bookmarkedPaths.length > 0)
                onClicked: {
                    if (pane.connection.bookmarkedPaths.length > 0)
                        bookmarksMenu.popup(bookmarkButton, 0, height);
                    else
                        pane.connection.toggleCurrentBookmark();
                }
            }
            AppIconButton {
                id: recentButton

                objectName: "sftpWorkspaceRecent"
                label: qsTranslate("SftpBrowser", "Recent paths")
                iconName: "history"
                visible: pane.connection?.placesAvailable ?? false
                enabled: pane.canNavigate && (pane.connection?.recentPaths?.length ?? 0) > 0
                onClicked: recentMenu.popup(recentButton, 0, height)
            }
        }

        StatusMessage {
            Layout.fillWidth: true
            visible: pane.status === "Connecting" || pane.status === "Loading" || pane.status.endsWith("Error")
            kind: pane.status.endsWith("Error") ? "error" : "info"
            text: pane.status === "ConnectionError" ? qsTranslate("ztermy::AppController", "The SFTP connection failed.") : pane.status === "DirectoryError" ? qsTranslate("ztermy::AppController", "The remote directory could not be loaded.") : pane.status === "Connecting" ? qsTranslate("SftpBrowser", "Connecting to SFTP") : qsTranslate("SftpBrowser", "Loading folder")
        }

        StatusMessage {
            Layout.fillWidth: true
            visible: !!pane.connection && pane.connection.mutationFailed
            kind: "error"
            text: qsTranslate("ztermy::AppController", "The remote file operation failed.")
        }

        RowLayout {
            Layout.fillWidth: true
            AppIconButton {
                objectName: "sftpWorkspaceRefresh"
                label: qsTranslate("SftpBrowser", "Refresh")
                iconName: "refresh"
                enabled: pane.canNavigate && (pane.connection.path.length > 0 || pane.connection.homePath.length > 0)
                onClicked: pane.connection.navigate(pane.connection.path || pane.connection.homePath)
            }
            AppIconButton {
                id: searchButton

                objectName: "sftpWorkspaceSearch"
                label: qsTranslate("SftpBrowser", "Filter files")
                iconName: "search"
                selected: pane.filterVisible
                enabled: pane.canNavigate
                onClicked: pane.toggleFilter()
            }
            AppIconButton {
                label: qsTranslate("SftpBrowser", "New folder")
                iconName: "new-folder"
                enabled: pane.canChangeFiles
                onClicked: namePopup.present("createDirectory", label, "")
            }
            AppIconButton {
                label: qsTranslate("SftpBrowser", "New file")
                iconName: "new-file"
                enabled: pane.canChangeFiles
                onClicked: namePopup.present("createFile", label, "")
            }
            AppIconButton {
                objectName: "sftpWorkspaceDownloadSelected"
                label: qsTranslate("SftpBrowser", "Download selected")
                iconName: "download"
                enabled: pane.status === "Ready" && pane.canDownload && pane.directoryModel.selectedCount > 0
                onClicked: pane.downloadRequested(pane.directoryModel.selectedPaths())
            }
            AppIconButton {
                objectName: "sftpWorkspaceCopySelected"
                label: qsTr("Copy selected to other pane")
                iconName: "copy"
                visible: pane.canCopyToOtherPane
                enabled: pane.status === "Ready" && pane.directoryModel.selectedCount > 0
                onClicked: pane.copyBatchToOtherPaneRequested(pane.directoryModel.selectedPaths())
            }
            Item {
                Layout.fillWidth: true
            }
            AppIconButton {
                id: viewButton

                objectName: "sftpWorkspaceViewOptions"
                label: qsTr("View options")
                iconName: "more"
                enabled: pane.canNavigate
                onClicked: viewMenu.popup(viewButton, 0, height)
            }
        }

        AppTextField {
            id: filterField

            objectName: "sftpWorkspaceFilter"
            Layout.fillWidth: true
            visible: pane.filterVisible
            compact: true
            placeholderText: qsTranslate("SftpBrowser", "Filter files")
            accessibleName: qsTranslate("SftpBrowser", "Filter remote files")
            onTextEdited: pane.directoryModel.filterText = text
            Keys.onEscapePressed: pane.toggleFilter()
        }

        StatusMessage {
            Layout.fillWidth: true
            kind: "error"
            text: pane.uploadError
        }

        RowLayout {
            objectName: "sftpWorkspaceOwnershipHeader"
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 60
            visible: pane.showOwnershipColumns && fileList.count > 0
            spacing: 8

            Text {
                Layout.fillWidth: true
                text: qsTranslate("SftpBrowser", "Name")
                color: Theme.textMuted
                font.pixelSize: Theme.textCompact
            }
            Repeater {
                model: [
                    {
                        label: qsTranslate("SftpBrowser", "Modified"),
                        width: 80
                    },
                    {
                        label: qsTranslate("SftpBrowser", "Size"),
                        width: 60,
                        right: true
                    },
                    {
                        label: qsTranslate("SftpBrowser", "Type"),
                        width: 48,
                        optional: true
                    },
                    {
                        label: qsTranslate("SftpPermissionsDialog", "Owner"),
                        width: 64
                    },
                    {
                        label: qsTranslate("SftpPermissionsDialog", "Group"),
                        width: 64
                    }
                ]
                delegate: Text {
                    required property var modelData
                    Layout.preferredWidth: modelData.width
                    visible: !modelData.optional || pane.directoryModel?.sortColumn === "type"
                    text: modelData.label
                    color: Theme.textMuted
                    font.pixelSize: Theme.textCompact
                    horizontalAlignment: modelData.right ? Text.AlignRight : Text.AlignLeft
                    elide: Text.ElideRight
                }
            }
        }

        ListView {
            id: fileList

            objectName: "sftpWorkspaceRemoteList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: pane.directoryModel
            activeFocusOnTab: true
            Keys.onShortcutOverride: event => {
                if (clipboardUpload.acceptsShortcut(event))
                    event.accepted = true;
            }
            Keys.onPressed: event => clipboardUpload.handleShortcut(event, pane.directoryModel, fileList.currentIndex, pane.endpointLabel)
            ScrollBar.vertical: ScrollBar {}

            SftpUploadDropArea {
                id: uploadDropArea

                objectName: "sftpWorkspaceUploadDropArea"
                parent: fileList
                anchors.fill: parent
                visible: pane.status === "Ready" && !!pane.enqueueExternalUpload
                resolveDirectory: point => pane.uploadDirectoryAt(point)
                enqueueUpload: (urls, directory) => {
                    const submit = pane.enqueueExternalUpload;
                    return submit(urls, directory);
                }
            }

            Rectangle {
                parent: fileList
                anchors.fill: parent
                z: 1
                visible: !!pane.connection?.path && (pane.workspacePage?.dropHighlightPath === pane.connection.path || uploadDropArea.hoveredDirectory === pane.connection.path)
                color: "transparent"
                border.color: Theme.accent
            }

            delegate: ItemDelegate {
                id: row

                required property string name
                required property int index
                required property bool selected
                required property string entryType
                required property string remotePath
                required property var size
                required property var modifiedUtcSeconds
                readonly property bool isDirectory: entryType === "directory"
                readonly property var treeEntry: pane.treeView ? pane.directoryModel.entry(index) : ({})
                readonly property var ownership: pane.showOwnershipColumns ? pane.directoryModel.entry(index) : null
                width: fileList.width
                height: pane.compactRows ? 30 : 38
                text: name
                rightPadding: selectionBox.visible ? selectionBox.width + menuButton.width + 16 : 12
                highlighted: selected || pane.workspacePage?.dropHighlightPath === remotePath || uploadDropArea.hoveredDirectory === remotePath
                enabled: pane.canNavigate
                onDoubleClicked: openDirectory()
                Keys.onReturnPressed: openDirectory()

                function openDirectory() {
                    if (isDirectory)
                        pane.connection.navigate(remotePath);
                }

                function selectHere(modifiers) {
                    forceActiveFocus(Qt.MouseFocusReason);
                    pane.selectRow(index, remotePath, modifiers);
                }

                Keys.onPressed: event => {
                    if (treeEntry.expandable && event.modifiers === Qt.NoModifier && ((event.key === Qt.Key_Right && !treeEntry.expanded) || (event.key === Qt.Key_Left && treeEntry.expanded))) {
                        pane.directoryModel.toggleExpanded(index);
                        event.accepted = true;
                    } else if (event.key === Qt.Key_A && event.modifiers === Qt.ControlModifier) {
                        pane.directoryModel.selectRange(0, fileList.count - 1, true);
                        pane.rememberAnchor(index, remotePath);
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Space && name !== "..") {
                        pane.selectRow(index, remotePath, Qt.ControlModifier);
                        event.accepted = true;
                    } else if ((event.key === Qt.Key_Up || event.key === Qt.Key_Down) && (event.modifiers & Qt.ShiftModifier)) {
                        const target = Math.max(0, Math.min(fileList.count - 1, index + (event.key === Qt.Key_Up ? -1 : 1)));
                        pane.selectRow(target, pane.directoryModel.entry(target).remotePath, event.modifiers);
                        fileList.currentItem?.forceActiveFocus(Qt.ShortcutFocusReason);
                        event.accepted = true;
                    }
                }

                DragHandler {
                    enabled: !!pane.workspacePage?.transferEndpoint && row.name !== ".." && (row.isDirectory || row.entryType === "file")
                    acceptedDevices: PointerDevice.Mouse
                    target: null
                    cursorShape: Qt.DragCopyCursor
                    onGrabChanged: (transition, point) => {
                        if (transition === PointerDevice.GrabExclusive)
                            pane.workspacePage.beginFileDrag(row.selected ? pane.directoryModel.selectedPaths() : [row.remotePath]);
                        else if (transition === PointerDevice.UngrabExclusive || transition === PointerDevice.CancelGrabExclusive)
                            pane.workspacePage.endFileDrag(point.scenePosition, transition === PointerDevice.CancelGrabExclusive);
                    }
                    onActiveTranslationChanged: pane.workspacePage?.updateFileDrag(centroid.scenePosition)
                }

                TapHandler {
                    acceptedButtons: Qt.LeftButton
                    acceptedModifiers: Qt.NoModifier
                    onTapped: row.selectHere(Qt.NoModifier)
                }
                TapHandler {
                    acceptedButtons: Qt.LeftButton
                    acceptedModifiers: Qt.ControlModifier
                    onTapped: row.selectHere(Qt.ControlModifier)
                }
                TapHandler {
                    acceptedButtons: Qt.LeftButton
                    acceptedModifiers: Qt.ShiftModifier
                    onTapped: row.selectHere(Qt.ShiftModifier)
                }
                TapHandler {
                    acceptedButtons: Qt.LeftButton
                    acceptedModifiers: Qt.ControlModifier | Qt.ShiftModifier
                    onTapped: row.selectHere(Qt.ControlModifier | Qt.ShiftModifier)
                }

                contentItem: RowLayout {
                    spacing: 8

                    Item {
                        visible: pane.treeView && row.treeEntry.depth > 0
                        Layout.preferredWidth: Math.min(row.treeEntry.depth ?? 0, 6) * 12
                    }
                    AppIconButton {
                        objectName: "sftpWorkspaceTreeBranch-" + row.name
                        visible: pane.treeView && (row.treeEntry.expandable ?? false)
                        Layout.preferredWidth: 22
                        enabled: pane.status === "Ready" && !row.treeEntry.loading
                        label: row.treeEntry.expanded ? qsTranslate("SftpBrowser", "Collapse %1").arg(row.name) : qsTranslate("SftpBrowser", "Expand %1").arg(row.name)
                        toolTipText: row.treeEntry.loadError || label
                        iconColor: row.treeEntry.loadError ? Theme.danger : Theme.textSoft
                        iconName: row.treeEntry.expanded ? "chevron-down" : "chevron-right"
                        onClicked: pane.directoryModel.toggleExpanded(row.index)
                    }
                    Item {
                        visible: pane.treeView && !row.treeEntry.expandable
                        Layout.preferredWidth: 22
                    }

                    AppIcon {
                        Layout.preferredWidth: 16
                        Layout.preferredHeight: 16
                        name: row.isDirectory ? "folder" : "file"
                        color: Theme.textSoft
                    }
                    Text {
                        Layout.fillWidth: true
                        text: row.name
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        color: Theme.text
                        font.family: Theme.uiFont
                        font.pixelSize: Theme.textBody
                    }
                    Text {
                        Layout.preferredWidth: 80
                        visible: pane.wideList || pane.directoryModel?.sortColumn === "modified"
                        text: row.modifiedUtcSeconds ? Qt.formatDateTime(new Date(Number(row.modifiedUtcSeconds) * 1000), "MM-dd HH:mm") : "—"
                        color: Theme.textMuted
                        font.pixelSize: Theme.textCompact
                    }
                    Text {
                        Layout.preferredWidth: 60
                        visible: pane.wideList || pane.directoryModel?.sortColumn === "size"
                        text: row.isDirectory ? "—" : pane.formatSize(row.size)
                        horizontalAlignment: Text.AlignRight
                        color: Theme.textMuted
                        font.pixelSize: Theme.textCompact
                    }
                    Text {
                        Layout.preferredWidth: 48
                        visible: pane.directoryModel?.sortColumn === "type"
                        text: row.isDirectory ? qsTranslate("SftpBrowser", "Folder") : row.entryType === "file" ? qsTranslate("SftpBrowser", "File") : row.entryType
                        color: Theme.textMuted
                        elide: Text.ElideRight
                        font.pixelSize: Theme.textCompact
                    }
                    Repeater {
                        model: [row.ownership?.ownerId ?? null, row.ownership?.groupId ?? null]
                        delegate: Text {
                            required property var modelData
                            required property int index
                            objectName: "sftpWorkspaceOwnership-" + index
                            Layout.preferredWidth: 64
                            visible: pane.showOwnershipColumns
                            text: row.name === ".." ? "" : typeof modelData === "number" ? String(modelData) : "—"
                            color: Theme.textMuted
                            font.pixelSize: Theme.textCompact
                            elide: Text.ElideRight
                        }
                    }
                }

                AppIconButton {
                    id: menuButton

                    anchors.right: selectionBox.left
                    anchors.verticalCenter: parent.verticalCenter
                    visible: selectionBox.visible
                    iconName: "more"
                    label: qsTr("File actions")
                    onClicked: row.openMenu()
                }

                function openMenu() {
                    entryMenu.entryName = name;
                    entryMenu.entryPath = remotePath;
                    entryMenu.entryType = entryType;
                    entryMenu.entryMode = pane.directoryModel.entry(index).permissions ?? 0;
                    entryMenu.sourceConnection = pane.connection;
                    entryMenu.sourceDirectory = pane.connection.path;
                    entryMenu.copyPaths = selected ? pane.directoryModel.selectedPaths() : [remotePath];
                    entryMenu.popup(menuButton, 0, menuButton.height);
                }

                TapHandler {
                    acceptedButtons: Qt.RightButton
                    enabled: row.name !== ".."
                    onTapped: row.openMenu()
                }

                CheckBox {
                    id: selectionBox

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.name !== ".."
                    checked: row.selected
                    Accessible.name: row.name
                    onToggled: {
                        pane.directoryModel.setSelected(row.index, checked);
                        pane.rememberAnchor(row.index, row.remotePath);
                    }
                }
            }
        }
    }

    AppMenu {
        id: bookmarksMenu

        objectName: "sftpWorkspaceBookmarksMenu"

        AppMenuItem {
            objectName: "sftpWorkspaceToggleBookmark"
            enabled: pane.status === "Ready"
            text: bookmarkButton.selected ? qsTranslate("SftpBrowser", "Remove bookmark") : qsTranslate("SftpBrowser", "Bookmark this path")
            onTriggered: pane.connection.toggleCurrentBookmark()
        }
        AppMenuSeparator {}
        Instantiator {
            model: pane.connection?.bookmarkedPaths ?? []
            delegate: AppMenuItem {
                required property string modelData
                text: modelData
                Accessible.name: qsTranslate("SftpBrowser", "Open bookmarked remote path %1").arg(modelData)
                onTriggered: pane.connection.navigate(modelData)
            }
            onObjectAdded: (index, item) => bookmarksMenu.insertItem(index + 2, item)
            onObjectRemoved: (index, item) => bookmarksMenu.removeItem(item)
        }
    }

    AppMenu {
        id: recentMenu

        objectName: "sftpWorkspaceRecentMenu"

        Instantiator {
            model: pane.connection?.recentPaths ?? []
            delegate: AppMenuItem {
                required property string modelData
                text: modelData
                Accessible.name: qsTranslate("SftpBrowser", "Open recent remote path %1").arg(modelData)
                onTriggered: pane.connection.navigate(modelData)
            }
            onObjectAdded: (index, item) => recentMenu.insertItem(index, item)
            onObjectRemoved: (index, item) => recentMenu.removeItem(item)
        }
    }

    SftpWorkspaceRemoteViewMenu {
        id: viewMenu

        browser: pane
        canPaste: clipboardUpload.ready
        onTreeViewRequested: {
            entryMenu.close();
            pane.directoryModel.viewMode = pane.treeView ? "list" : "tree";
            pane.rememberAnchor(-1, "");
        }
    }

    AppMenu {
        id: entryMenu

        objectName: "sftpWorkspaceEntryMenu"
        property string entryName: ""
        property string entryPath: ""
        property string entryType: ""
        property int entryMode: 0
        property var sourceConnection: null
        property string sourceDirectory: ""
        property var copyPaths: []
        readonly property string moveDirectory: pane.treeView ? pane.parentPath(entryPath) : sourceDirectory
        readonly property bool singleMoveDirectory: !pane.treeView || copyPaths.every(path => pane.parentPath(path) === moveDirectory)
        readonly property bool canOpenExternal: pane.status === "Ready" && entryType === "file" && !!sourceConnection && sourceConnection === pane.connection
        readonly property bool canUploadHere: pane.canPickLocalUpload && sourceConnection === pane.connection && sourceDirectory === pane.connection?.path
        AppMenuItem {
            text: qsTranslate("SftpBrowser", "Upload files")
            visible: entryMenu.entryType === "directory"
            enabled: entryMenu.canUploadHere
            onTriggered: pane.pickLocalUpload(false, entryMenu.entryPath)
        }
        AppMenuItem {
            text: qsTranslate("SftpBrowser", "Upload folder")
            visible: entryMenu.entryType === "directory"
            enabled: entryMenu.canUploadHere
            onTriggered: pane.pickLocalUpload(true, entryMenu.entryPath)
        }
        AppMenuItem {
            objectName: "sftpWorkspacePasteFilesHere"
            text: qsTranslate("SftpClipboardUploadDialog", "Paste files")
            visible: entryMenu.entryType === "directory"
            enabled: clipboardUpload.ready && entryMenu.sourceConnection === pane.connection
            onTriggered: pane.requestClipboardUpload(entryMenu.entryPath)
        }
        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Copy")
            enabled: !!pane.enqueueClipboardCopy && pane.canChangeFiles && entryMenu.sourceConnection === pane.connection
            onTriggered: clipboardUpload.captureCopy(entryMenu.copyPaths)
        }
        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Cut")
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection
            onTriggered: clipboardUpload.captureCut(entryMenu.copyPaths)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceRemoteCopyPaths"
            text: entryMenu.copyPaths.length > 1 ? qsTranslate("SftpSidebarEntryActions", "Copy paths") : qsTranslate("SftpBrowser", "Copy path")
            enabled: pane.visible && pane.status === "Ready" && entryMenu.copyPaths.length > 0 && entryMenu.sourceConnection === pane.connection && entryMenu.sourceDirectory === pane.connection.path
            onTriggered: pane.copyPathTextRequested(entryMenu.copyPaths)
        }
        AppMenuItem {
            text: qsTranslate("SftpTextPreviewDialog", "Preview text")
            enabled: pane.status === "Ready" && entryMenu.entryType === "file"
            onTriggered: previewDialog.present(entryMenu.entryPath, entryMenu.entryName)
        }
        AppMenuItem {
            text: qsTranslate("SftpTextEditDialog", "Edit remote text")
            enabled: pane.status === "Ready" && entryMenu.entryType === "file"
            onTriggered: editorDialog.present(entryMenu.entryPath, entryMenu.entryName)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceExternalOpen"
            text: qsTranslate("SftpSidebarEntryActions", "Open in default app")
            visible: entryMenu.entryType === "file"
            enabled: entryMenu.canOpenExternal
            onTriggered: externalDialog.present(entryMenu.entryPath, entryMenu.entryName, false)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceExternalChoose"
            text: qsTranslate("SftpSidebarEntryActions", "Open with…")
            visible: entryMenu.entryType === "file"
            enabled: entryMenu.canOpenExternal
            onTriggered: externalDialog.present(entryMenu.entryPath, entryMenu.entryName, true)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceCopyEntry"
            text: qsTr("Copy to other pane")
            visible: pane.canCopyToOtherPane
            enabled: pane.status === "Ready" && (entryMenu.entryType === "file" || entryMenu.entryType === "directory")
            onTriggered: {
                if (entryMenu.copyPaths.length === 1 && entryMenu.entryType === "file")
                    pane.copyToOtherPaneRequested(entryMenu.entryPath);
                else
                    pane.copyBatchToOtherPaneRequested(entryMenu.copyPaths);
            }
        }
        AppMenuItem {
            objectName: "sftpWorkspacePackedDownload"
            text: qsTranslate("SftpSidebarEntryActions", "Packed download")
            visible: pane.canDownload && (entryMenu.entryType === "directory" || entryMenu.copyPaths.length > 1)
            enabled: pane.status === "Ready" && entryMenu.sourceConnection === pane.connection
            onTriggered: pane.packedDownloadRequested(entryMenu.copyPaths)
        }
        AppMenuItem {
            text: qsTranslate("SftpBrowser", "Rename")
            enabled: pane.canChangeFiles
            onTriggered: {
                namePopup.renamePath = entryMenu.entryPath;
                namePopup.present("rename", qsTranslate("SftpBrowser", "Rename %1").arg(entryMenu.entryName), entryMenu.entryName);
            }
        }
        AppMenuItem {
            text: qsTranslate("SftpPermissionsDialog", "Permissions")
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection && (entryMenu.entryType === "file" || entryMenu.entryType === "directory")
            onTriggered: permissionsDialog.present(entryMenu.entryPath, entryMenu.entryName, entryMenu.entryMode)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceMoveToFolder"
            text: qsTranslate("SftpSidebarEntryActions", "Move to folder…")
            enabled: pane.visible && pane.canChangeFiles && entryMenu.sourceConnection === pane.connection && entryMenu.sourceDirectory === pane.connection.path
            onTriggered: {
                movePopup.source = pane.connection;
                movePopup.sourceDirectory = entryMenu.sourceDirectory;
                movePopup.paths = entryMenu.copyPaths.slice();
                movePopup.present("move", text, entryMenu.moveDirectory, pane.directoryModel?.visibleDirectoryPaths?.());
            }
        }
        AppMenuItem {
            objectName: "sftpWorkspaceMoveToParent"
            text: qsTranslate("SftpSidebarEntryActions", "Move to parent folder")
            visible: entryMenu.entryPath.lastIndexOf("/") > 0
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection && entryMenu.singleMoveDirectory
            onTriggered: pane.connection.moveEntriesToParent(entryMenu.copyPaths, entryMenu.entryPath)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceDuplicateEntry"
            text: qsTranslate("SftpSidebarEntryActions", "Create a copy")
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection && (entryMenu.entryType === "file" || entryMenu.entryType === "directory")
            onTriggered: pane.duplicateRequested(entryMenu.copyPaths)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceCreateArchive"
            text: qsTranslate("SftpArchiveDialog", "Create archive")
            visible: entryMenu.entryType === "file" || entryMenu.entryType === "directory"
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection && archiveDialog.canArchive(entryMenu.copyPaths)
            onTriggered: archiveDialog.present(entryMenu.copyPaths, entryMenu.entryName)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceExtractArchive"
            text: qsTranslate("SftpArchiveDialog", "Extract archive")
            visible: entryMenu.entryType === "file" && entryMenu.copyPaths.length === 1 && archiveDialog.isExtractableName(entryMenu.entryName)
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection
            onTriggered: archiveDialog.presentExtraction(entryMenu.entryPath, entryMenu.entryName)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceDeleteEntry"
            text: qsTranslate("SftpBrowser", "Delete")
            enabled: pane.canChangeFiles && entryMenu.sourceConnection === pane.connection && entryMenu.sourceDirectory === pane.connection.path
            onTriggered: deleteDialog.present(entryMenu.copyPaths, entryMenu.entryName, entryMenu.entryType === "directory", null)
        }
    }

    SftpEntryNamePopup {
        id: movePopup

        objectName: "sftpWorkspaceMoveToFolderPopup"
        property var source: null
        property string sourceDirectory: ""
        property var paths: []
        inputPlaceholder: qsTranslate("SftpSidebarEntryActions", "Absolute remote folder path")
        acceptLabel: qsTranslate("SftpSidebarEntryActions", "Move")
        onNameSubmitted: destination => {
            if (!pane.visible || !pane.canChangeFiles || source !== pane.connection || sourceDirectory !== pane.connection.path) {
                close();
                return;
            }
            if (source.moveEntriesToDirectory(paths, sourceDirectory, destination))
                close();
            else
                errorMessage = qsTranslate("SftpSidebarEntryActions", "The move could not be queued. Check the destination folder.");
        }
    }

    SftpRemoteDeletionDialog {
        id: deleteDialog

        objectName: "sftpWorkspaceDeleteDialog"
        directory: pane.connection?.path ?? ""
        session: pane.connection
        ready: pane.visible && pane.canChangeFiles
        onRemovalRequested: (paths, folder) => {
            if (folder || paths.length > 1)
                session.removeSelection(directory, paths);
            else
                session.removeEntry(paths[0], false);
        }
    }

    SftpTextPreviewDialog {
        id: previewDialog

        session: pane.connection?.previewSession ?? null
    }

    SftpTextEditDialog {
        id: editorDialog

        session: previewDialog.session
    }

    SftpExternalEditDialog {
        id: externalDialog

        session: previewDialog.session
    }

    SftpArchiveDialog {
        id: archiveDialog

        session: previewDialog.session
        directory: pane.connection?.path ?? ""
        onArchiveCreated: pane.connection.navigate(pane.connection.path)
    }

    SftpClipboardUploadDialog {
        id: clipboardUpload

        objectName: "sftpWorkspaceClipboardUpload"
        transferController: pane.workspacePage?.side?.workspace?.controller ?? null
        session: pane.connection
        cutSession: pane.connection?.previewSession ?? null
        directory: pane.connection?.path ?? ""
        ready: pane.visible && pane.status === "Ready" && !!pane.enqueueExternalUpload
        fileClipboard: SftpFileClipboard {
            objectName: "sftpWorkspaceFileClipboard"
        }
        enqueueUpload: (_, target, urls) => {
            const submit = pane.enqueueExternalUpload;
            return submit(urls, target);
        }
        enqueueCopy: pane.enqueueClipboardCopy
        onSessionChanged: pane.uploadError = ""
        onDirectoryChanged: pane.uploadError = ""
        onReadFailed: code => pane.uploadError = clipboardUpload.messageForError(code)
        onDirectoryMoved: pane.connection?.navigate(clipboardUpload.directory)
    }

    SftpPermissionsDialog {
        id: permissionsDialog

        target: pane.connection
        available: pane.visible && pane.canChangeFiles
    }

    SftpEntryNamePopup {
        id: namePopup

        property string renamePath: ""
        onNameSubmitted: name => {
            if (!pane.canChangeFiles)
                return;
            const accepted = mode === "rename" ? pane.connection.renameEntry(renamePath, name) : pane.connection.createEntry(name, mode === "createDirectory");
            if (accepted)
                close();
        }
    }

    HostKeyPrompt {
        anchors.fill: parent
        z: 2
        controller: trustPrompt
        focusRestoreItem: pane.focusRestoreItem
    }
}
