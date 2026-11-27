pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: pane

    required property var fileBrowser
    property var workspacePage: null
    property bool canUpload: false
    property bool canCopyLocally: false
    property bool canDuplicate: false
    property var enqueueClipboardCopy: null
    property var enqueueExternalFiles: null
    property string clipboardReadError: ""
    property string mutationError: ""
    property bool filterVisible: false
    property string filterText: ""
    property bool showHidden: false
    property bool compactRows: false
    property string sortColumn: "name"
    property bool sortAscending: true
    property bool directoriesFirst: true
    readonly property bool expandedDetails: width >= 500
    readonly property int detailActionWidth: canCopyLocally ? 116 : 176
    readonly property bool canMutate: !!directoryPath && typeof fileBrowser?.createEntry === "function" && !fileBrowser.busy && !fileBrowser.error && !fileBrowser.mutationPending
    property var selection: new Set()
    property string selectionAnchor: ""
    readonly property var selectedPaths: Array.from(selection)
    readonly property var orderedEntries: {
        const source = fileBrowser?.entries ?? [];
        if (sortColumn === "name" && sortAscending && directoriesFirst)
            return source;
        return Array.from(source).sort((a, b) => compareEntries(a, b));
    }
    readonly property var entries: {
        const needle = filterText.trim().toLowerCase();
        if (showHidden && !needle)
            return orderedEntries;
        return orderedEntries.filter(entry => (showHidden || !entry.hidden) && (!needle || entry.name.toLowerCase().includes(needle)));
    }
    readonly property string directoryPath: fileBrowser?.path ?? ""
    readonly property var places: fileBrowser?.places ?? null
    signal insertRequested(string path)
    signal uploadRequested(var paths)
    signal copyRequested(var paths)
    signal copyPathTextRequested(var paths)
    signal duplicateRequested(var paths)

    onPlacesChanged: {
        bookmarksMenu.close();
        recentMenu.close();
    }
    onVisibleChanged: {
        if (!visible) {
            bookmarksMenu.close();
            recentMenu.close();
        }
    }
    onDirectoryPathChanged: {
        selection = new Set();
        selectionAnchor = "";
        clipboardReadError = "";
        mutationError = "";
    }
    onEntriesChanged: {
        if (selection.size === 0 && !selectionAnchor)
            return;
        const available = new Set(entries.map(entry => entry.path));
        selection = new Set(selectedPaths.filter(path => available.has(path)));
        if (!available.has(selectionAnchor))
            selectionAnchor = "";
    }

    function selectRow(index, modifiers) {
        const entry = entries[index];
        if (!entry)
            return;
        localFileList.currentIndex = index;
        const keep = (modifiers & Qt.ControlModifier) !== 0;
        const next = keep ? new Set(selection) : new Set();
        if (modifiers & Qt.ShiftModifier) {
            const anchor = entries.findIndex(item => item.path === selectionAnchor);
            const start = anchor < 0 ? index : Math.min(anchor, index);
            const end = anchor < 0 ? index : Math.max(anchor, index);
            for (let row = start; row <= end; ++row)
                next.add(entries[row].path);
            if (anchor < 0)
                selectionAnchor = entry.path;
        } else {
            if (keep && next.has(entry.path))
                next.delete(entry.path);
            else
                next.add(entry.path);
            selectionAnchor = entry.path;
        }
        selection = next;
    }

    function extension(entry) {
        const dot = entry.name.lastIndexOf(".");
        return entry.directory || dot <= 0 ? "" : entry.name.slice(dot + 1).toLowerCase();
    }

    function compareEntries(a, b) {
        if (directoriesFirst && !!a.directory !== !!b.directory)
            return a.directory ? -1 : 1;
        let value = 0;
        if (sortColumn === "modified")
            value = (a.modifiedUtcMs ?? 0) - (b.modifiedUtcMs ?? 0);
        else if (sortColumn === "size")
            value = (a.directory ? 0 : (a.size ?? 0)) - (b.directory ? 0 : (b.size ?? 0));
        else if (sortColumn === "type")
            value = extension(a).localeCompare(extension(b));
        const names = a.name.toLowerCase().localeCompare(b.name.toLowerCase()) || a.name.localeCompare(b.name);
        return (value || names) * (sortAscending ? 1 : -1);
    }

    function chooseSort(column, toggleDirection) {
        if (sortColumn === column) {
            if (toggleDirection)
                sortAscending = !sortAscending;
        } else {
            sortColumn = column;
            sortAscending = true;
        }
    }

    function modifiedText(entry) {
        return entry.modifiedUtcMs === undefined ? "—" : Qt.formatDateTime(new Date(entry.modifiedUtcMs), "yyyy-MM-dd HH:mm");
    }

    function sizeText(entry) {
        return entry.directory ? "—" : qsTr("%1 bytes").arg(entry.size ?? 0);
    }

    component LocalSortMenuItem: AppMenuItem {
        required property string column
        objectName: "sftpLocalSortMenu-" + column
        checkable: true
        checked: pane.sortColumn === column
        onTriggered: pane.chooseSort(column, false)
    }

    component LocalSortHeading: ToolButton {
        id: heading

        required property string column
        required property string label
        text: label + (pane.sortColumn !== column ? "" : pane.sortAscending ? " ↑" : " ↓")
        Accessible.name: text
        implicitHeight: 26
        hoverEnabled: true
        onClicked: pane.chooseSort(column, true)
        contentItem: Text {
            text: heading.text
            color: Theme.textSoft
            font.family: Theme.uiFont
            font.pixelSize: Theme.textCompact
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
        }
        background: Rectangle {
            radius: Theme.radiusSmall
            color: heading.hovered ? Theme.controlHover : "transparent"
            border.color: heading.visualFocus ? Theme.focus : "transparent"
        }
    }

    function handleSelectionKey(event) {
        const index = localFileList.currentIndex;
        if (clipboard.acceptsShortcut(event)) {
            event.accepted = true;
            if (event.isAutoRepeat)
                return;
            const entry = entries[index];
            if (event.key === Qt.Key_C)
                clipboard.captureCopy(selectedPaths.length > 0 ? selectedPaths : entry ? [entry.path] : []);
            else if (event.key === Qt.Key_X)
                clipboard.captureCut(selectedPaths.length > 0 ? selectedPaths : entry ? [entry.path] : []);
            else
                clipboard.requestPaste(entry?.directory && selectedPaths.length === 1 && selection.has(entry.path) ? entry.path : directoryPath, "");
            return;
        }
        if (event.key === Qt.Key_A && event.modifiers === Qt.ControlModifier) {
            selection = new Set(entries.map(entry => entry.path));
            selectionAnchor = entries[index]?.path ?? "";
        } else if (event.key === Qt.Key_Space && index >= 0) {
            selectRow(index, Qt.ControlModifier);
        } else if ((event.key === Qt.Key_Up || event.key === Qt.Key_Down) && (event.modifiers & Qt.ShiftModifier) && entries.length > 0) {
            const target = Math.max(0, Math.min(entries.length - 1, index + (event.key === Qt.Key_Up ? -1 : 1)));
            selectRow(target, event.modifiers);
            localFileList.positionViewAtIndex(target, ListView.Contain);
            localFileList.currentItem?.focusRow(Qt.ShortcutFocusReason);
        } else {
            return;
        }
        event.accepted = true;
    }

    function pathsForEntry(path) {
        return selection.has(path) ? selectedPaths : [path];
    }

    function dropDirectoryAt(position) {
        const point = localFileList.mapFromItem(null, position);
        if (!localFileList.contains(point))
            return "";
        const content = localFileList.mapToItem(localFileList.contentItem, point);
        const entry = entries[localFileList.indexAt(content.x, content.y)];
        return entry?.directory ? entry.path : directoryPath;
    }

    function focusPath() {
        return pathBar.focusPath();
    }

    function importExternalFiles(owner, directory, urls) {
        const submit = enqueueExternalFiles;
        return !!submit && submit(owner, directory, urls);
    }

    function toggleFilter() {
        filterVisible = !filterVisible;
        if (filterVisible)
            filterField.forceActiveFocus();
        else {
            filterText = "";
            searchButton.forceActiveFocus();
        }
    }

    function editLocalName(mode, heading, path, name) {
        nameDialog.owner = fileBrowser;
        nameDialog.origin = directoryPath;
        nameDialog.path = path;
        mutationError = "";
        nameDialog.present(mode, heading, name);
    }

    function confirmTrash(paths) {
        trashDialog.owner = fileBrowser;
        trashDialog.origin = directoryPath;
        trashDialog.paths = Array.from(paths);
        trashDialog.openFrom(localFileList.currentItem ?? localFileList);
    }

    color: Theme.contentBackground

    Connections {
        target: pane.fileBrowser
        ignoreUnknownSignals: true

        function onMutationFinished(directory, reason) {
            if (directory !== pane.directoryPath)
                return;
            pane.mutationError = !reason ? "" : reason === "invalid-name" ? qsTr("This name is not valid on Windows.") : reason === "exists" ? qsTr("An item with this name already exists.") : reason === "trash-failed" ? qsTr("Some items could not be moved to the Recycle Bin.") : qsTr("The file operation could not be completed.");
        }
    }

    SftpEntryNamePopup {
        id: nameDialog

        objectName: "sftpLocalNameDialog"
        property var owner: null
        property string origin: ""
        property string path: ""
        onNameSubmitted: name => {
            if (!pane.canMutate || owner !== pane.fileBrowser || origin !== pane.directoryPath) {
                close();
                return;
            }
            if (mode === "rename" ? owner.renameEntry(origin, path, name) : owner.createEntry(origin, name, mode === "createDirectory"))
                close();
        }
    }

    ConfirmationDialog {
        id: trashDialog

        objectName: "sftpLocalTrashDialog"
        property var owner: null
        property string origin: ""
        property var paths: []
        heading: qsTr("Move to Recycle Bin?")
        description: qsTr("Move %1 selected items to the Recycle Bin?").arg(paths.length)
        acceptText: qsTr("Move to Recycle Bin")
        acceptObjectName: "sftpLocalTrashAccept"
        destructive: true
        acceptEnabled: pane.canMutate && owner === pane.fileBrowser && origin === pane.directoryPath
        onAccepted: {
            if (acceptEnabled)
                owner.trashEntries(origin, paths);
        }
    }

    AppMenu {
        id: newMenu

        AppMenuItem {
            objectName: "sftpLocalNewFolder"
            text: qsTranslate("SftpBrowser", "New folder")
            enabled: pane.canMutate
            onTriggered: pane.editLocalName("createDirectory", text, "", "")
        }
        AppMenuItem {
            objectName: "sftpLocalNewFile"
            text: qsTranslate("SftpBrowser", "New file")
            enabled: pane.canMutate
            onTriggered: pane.editLocalName("createFile", text, "", "")
        }
    }

    AppMenu {
        id: localViewMenu

        objectName: "sftpWorkspaceLocalViewMenu"

        AppMenuItem {
            text: qsTranslate("SftpBrowser", "Copy path")
            enabled: pane.directoryPath.length > 0
            onTriggered: pane.copyPathTextRequested([pane.directoryPath])
        }
        AppMenuSeparator {}
        AppMenuItem {
            objectName: "sftpLocalShowHidden"
            text: qsTranslate("SftpBrowser", "Show hidden files")
            checkable: true
            checked: pane.showHidden
            onTriggered: pane.showHidden = !pane.showHidden
        }
        AppMenuItem {
            objectName: "sftpLocalCompactRows"
            text: qsTranslate("SftpWorkspaceRemotePane", "Compact list")
            checkable: true
            checked: pane.compactRows
            onTriggered: pane.compactRows = !pane.compactRows
        }
        AppMenuItem {
            text: qsTranslate("SftpBrowser", "Directories first")
            checkable: true
            checked: pane.directoriesFirst
            onTriggered: pane.directoriesFirst = !pane.directoriesFirst
        }
        AppMenuSeparator {}
        LocalSortMenuItem {
            column: "name"
            text: qsTranslate("SftpBrowser", "Name")
        }
        LocalSortMenuItem {
            column: "modified"
            text: qsTranslate("SftpBrowser", "Modified")
        }
        LocalSortMenuItem {
            column: "size"
            text: qsTranslate("SftpBrowser", "Size")
        }
        LocalSortMenuItem {
            column: "type"
            text: qsTranslate("SftpBrowser", "Type")
        }
        AppMenuItem {
            text: qsTranslate("SftpWorkspaceRemotePane", "Descending")
            checkable: true
            checked: !pane.sortAscending
            onTriggered: pane.sortAscending = !pane.sortAscending
        }
    }

    AppMenu {
        id: entryMenu

        objectName: "sftpWorkspaceLocalEntryMenu"
        property var paths: []
        property string sourceDirectory: ""
        property var sourceBrowser: null
        property string archivePath: ""
        property string archiveName: ""
        property string pasteDirectory: ""
        property string entryName: ""
        readonly property bool canMutate: pane.canMutate && sourceBrowser === pane.fileBrowser && sourceDirectory === pane.directoryPath

        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Copy")
            enabled: clipboard.ready && entryMenu.sourceBrowser === pane.fileBrowser && entryMenu.sourceDirectory === pane.directoryPath
            onTriggered: clipboard.captureCopy(entryMenu.paths)
        }
        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Cut")
            enabled: clipboard.ready && clipboard.localCutEnabled && entryMenu.sourceBrowser === pane.fileBrowser && entryMenu.sourceDirectory === pane.directoryPath
            onTriggered: clipboard.captureCut(entryMenu.paths)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceLocalCopyPaths"
            text: entryMenu.paths.length > 1 ? qsTranslate("SftpSidebarEntryActions", "Copy paths") : qsTranslate("SftpBrowser", "Copy path")
            enabled: pane.visible && entryMenu.paths.length > 0 && entryMenu.sourceBrowser === pane.fileBrowser && entryMenu.sourceDirectory === pane.directoryPath
            onTriggered: pane.copyPathTextRequested(entryMenu.paths)
        }
        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Paste files")
            enabled: clipboard.ready && entryMenu.sourceBrowser === pane.fileBrowser && entryMenu.sourceDirectory === pane.directoryPath
            onTriggered: clipboard.requestPaste(entryMenu.pasteDirectory, "")
        }
        AppMenuItem {
            objectName: "sftpWorkspaceLocalDuplicateEntry"
            text: qsTranslate("SftpSidebarEntryActions", "Create a copy")
            enabled: pane.canDuplicate && entryMenu.sourceDirectory === pane.directoryPath
            onTriggered: pane.duplicateRequested(entryMenu.paths)
        }
        AppMenuItem {
            objectName: "sftpWorkspaceLocalExtractArchive"
            text: qsTranslate("SftpArchiveDialog", "Extract archive")
            visible: entryMenu.archivePath !== "" && entryMenu.paths.length === 1
            enabled: entryMenu.sourceBrowser === pane.fileBrowser && entryMenu.sourceDirectory === pane.directoryPath
            onTriggered: localArchiveDialog.presentExtraction(entryMenu.archivePath, entryMenu.archiveName)
        }
        AppMenuItem {
            objectName: "sftpLocalRename"
            text: qsTranslate("SftpBrowser", "Rename")
            enabled: entryMenu.canMutate && entryMenu.paths.length === 1
            onTriggered: pane.editLocalName("rename", qsTranslate("SftpBrowser", "Rename %1").arg(entryMenu.entryName), entryMenu.paths[0], entryMenu.entryName)
        }
        AppMenuItem {
            objectName: "sftpLocalTrash"
            text: qsTr("Move to Recycle Bin")
            enabled: entryMenu.canMutate && entryMenu.paths.length > 0
            onTriggered: pane.confirmTrash(entryMenu.paths)
        }
    }

    SftpClipboardUploadDialog {
        id: clipboard

        objectName: "sftpWorkspaceLocalClipboard"
        localTarget: true
        transferController: pane.workspacePage?.side?.workspace?.controller ?? null
        session: pane.fileBrowser
        cutSession: null
        localCutEnabled: !!transferController
        directory: pane.directoryPath
        ready: pane.visible && pane.canDuplicate && (!!pane.enqueueClipboardCopy || !!pane.enqueueExternalFiles)
        enqueueCopy: pane.enqueueClipboardCopy
        fileClipboard: SftpFileClipboard {}
        enqueueUpload: (owner, directory, urls) => pane.importExternalFiles(owner, directory, urls)
        onReadFailed: code => pane.clipboardReadError = clipboard.messageForError(code)
        onDirectoryMoved: pane.fileBrowser.refresh()
    }

    AppMenu {
        id: bookmarksMenu

        objectName: "sftpWorkspaceLocalBookmarksMenu"

        AppMenuItem {
            text: bookmarkButton.selected ? qsTranslate("SftpBrowser", "Remove bookmark") : qsTranslate("SftpBrowser", "Bookmark this path")
            enabled: pane.directoryPath.length > 0 && !pane.fileBrowser.busy && !pane.fileBrowser.error
            onTriggered: pane.fileBrowser.toggleCurrentBookmark()
        }
        AppMenuSeparator {}
        Instantiator {
            model: pane.places?.bookmarkedPaths ?? []
            delegate: AppMenuItem {
                required property string modelData
                text: modelData
                onTriggered: pane.fileBrowser.navigate(modelData)
            }
            onObjectAdded: (index, item) => bookmarksMenu.insertItem(index + 2, item)
            onObjectRemoved: (index, item) => bookmarksMenu.removeItem(item)
        }
    }

    AppMenu {
        id: recentMenu

        objectName: "sftpWorkspaceLocalRecentMenu"

        Instantiator {
            model: pane.places?.recentPaths ?? []
            delegate: AppMenuItem {
                required property string modelData
                text: modelData
                onTriggered: pane.fileBrowser.navigate(modelData)
            }
            onObjectAdded: (index, item) => recentMenu.insertItem(index, item)
            onObjectRemoved: (index, item) => recentMenu.removeItem(item)
        }
    }

    SftpArchiveDialog {
        id: localArchiveDialog

        objectName: "sftpWorkspaceLocalArchiveDialog"
        localSource: true
        session: pane.fileBrowser
        directory: pane.directoryPath
        onArchiveCreated: pane.fileBrowser.refresh()
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 6

            AppIconButton {
                objectName: "sftpWorkspaceLocalBack"
                label: qsTranslate("SftpBrowser", "Previous folder")
                iconName: "chevron-left"
                enabled: !pane.fileBrowser.busy && pane.fileBrowser.canGoBack
                onClicked: pane.fileBrowser.goBack()
            }
            AppIconButton {
                objectName: "sftpWorkspaceLocalForward"
                label: qsTranslate("SftpBrowser", "Next folder")
                iconName: "chevron-right"
                enabled: !pane.fileBrowser.busy && pane.fileBrowser.canGoForward
                onClicked: pane.fileBrowser.goForward()
            }
            AppIconButton {
                label: qsTranslate("SftpBrowser", "Home folder")
                iconName: "home"
                onClicked: pane.fileBrowser.goHome()
            }
            ActionButton {
                text: qsTr("Up")
                iconName: "chevron-up"
                accessibleName: qsTr("Open parent local directory")
                onClicked: pane.fileBrowser.navigateUp()
            }

            SftpPathBar {
                id: pathBar

                Layout.fillWidth: true
                localPath: true
                path: pane.directoryPath
                inputObjectName: "sftpWorkspaceLocalPath"
                inputLabel: qsTr("Local directory path")
                onNavigate: value => pane.fileBrowser.navigate(value)
                onEditingCancelled: localFileList.forceActiveFocus(Qt.ShortcutFocusReason)
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 6
            ActionButton {
                text: qsTr("Refresh")
                iconName: "refresh"
                accessibleName: qsTr("Refresh local directory")
                onClicked: pane.fileBrowser.refresh()
            }

            AppIconButton {
                id: searchButton

                objectName: "sftpWorkspaceLocalSearch"
                label: qsTranslate("SftpBrowser", "Filter files")
                iconName: "search"
                selected: pane.filterVisible
                onClicked: pane.toggleFilter()
            }

            AppIconButton {
                id: bookmarkButton

                objectName: "sftpWorkspaceLocalBookmark"
                label: qsTranslate("SftpBrowser", "Manage bookmark for current path")
                iconName: "bookmark"
                visible: !!pane.places
                selected: pane.places?.bookmarkedPaths.includes(pane.directoryPath) ?? false
                enabled: !pane.fileBrowser.busy && ((pane.places?.bookmarkedPaths.length ?? 0) > 0 || (pane.directoryPath.length > 0 && !pane.fileBrowser.error))
                onClicked: {
                    if (pane.places.bookmarkedPaths.length > 0)
                        bookmarksMenu.popup(bookmarkButton, 0, height);
                    else
                        pane.fileBrowser.toggleCurrentBookmark();
                }
            }
            AppIconButton {
                id: recentButton

                objectName: "sftpWorkspaceLocalRecent"
                label: qsTranslate("SftpBrowser", "Recent paths")
                iconName: "history"
                visible: !!pane.places
                enabled: !pane.fileBrowser.busy && (pane.places?.recentPaths.length ?? 0) > 0
                onClicked: recentMenu.popup(recentButton, 0, height)
            }

            ActionButton {
                objectName: "sftpLocalNewMenu"
                visible: typeof pane.fileBrowser?.createEntry === "function"
                enabled: pane.canMutate
                text: qsTr("New")
                onClicked: newMenu.popup()
            }

            AppIconButton {
                objectName: "sftpWorkspaceLocalTransferSelected"
                visible: pane.canCopyLocally || pane.canUpload
                enabled: pane.selectedPaths.length > 0
                label: pane.canCopyLocally ? qsTranslate("SftpWorkspaceRemotePane", "Copy selected to other pane") : qsTranslate("SftpBrowser", "Upload")
                iconName: pane.canCopyLocally ? "copy" : "upload"
                onClicked: {
                    if (pane.canCopyLocally)
                        pane.copyRequested(pane.selectedPaths);
                    else
                        pane.uploadRequested(pane.selectedPaths);
                }
            }

            Item {
                Layout.fillWidth: true
            }
            AppIconButton {
                id: viewButton

                objectName: "sftpWorkspaceLocalViewOptions"
                label: qsTranslate("SftpWorkspaceRemotePane", "View options")
                iconName: "more"
                onClicked: localViewMenu.popup(viewButton, 0, height)
            }
        }

        AppTextField {
            id: filterField

            objectName: "sftpWorkspaceLocalFilter"
            Layout.fillWidth: true
            visible: pane.filterVisible
            compact: true
            text: pane.filterText
            placeholderText: qsTranslate("SftpBrowser", "Filter files")
            accessibleName: qsTranslate("SftpBrowser", "Filter files")
            onTextEdited: pane.filterText = text
            Keys.onEscapePressed: pane.toggleFilter()
        }

        StatusMessage {
            Layout.fillWidth: true
            text: pane.fileBrowser.error || pane.mutationError || pane.clipboardReadError
            kind: "error"
        }

        RowLayout {
            objectName: "sftpLocalColumnHeading"
            Layout.fillWidth: true
            Layout.leftMargin: 30
            Layout.rightMargin: 8
            visible: pane.expandedDetails
            spacing: 8

            LocalSortHeading {
                objectName: "sftpLocalSortName"
                Layout.fillWidth: true
                column: "name"
                label: qsTranslate("SftpBrowser", "Name")
            }
            LocalSortHeading {
                objectName: "sftpLocalSortModified"
                Layout.preferredWidth: 112
                column: "modified"
                label: qsTranslate("SftpBrowser", "Modified")
            }
            LocalSortHeading {
                objectName: "sftpLocalSortSize"
                Layout.preferredWidth: 72
                column: "size"
                label: qsTranslate("SftpBrowser", "Size")
            }
            Item {
                Layout.preferredWidth: pane.detailActionWidth
            }
        }

        ListView {
            id: localFileList

            objectName: "localFileList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 4
            model: pane.entries
            Keys.onShortcutOverride: event => {
                if (clipboard.acceptsShortcut(event))
                    event.accepted = true;
            }
            Keys.onPressed: event => pane.handleSelectionKey(event)

            SftpUploadDropArea {
                id: externalFileDrop

                objectName: "sftpWorkspaceLocalExternalDrop"
                parent: localFileList
                anchors.fill: parent
                visible: pane.canDuplicate && !!pane.enqueueExternalFiles
                resolveDirectory: point => pane.dropDirectoryAt(localFileList.mapToItem(null, point))
                enqueueUpload: (urls, directory) => pane.importExternalFiles(pane.fileBrowser, directory, urls)
            }

            Rectangle {
                parent: localFileList
                anchors.fill: parent
                z: 1
                visible: !!pane.directoryPath && (pane.workspacePage?.dropHighlightPath === pane.directoryPath || externalFileDrop.hoveredDirectory === pane.directoryPath)
                color: "transparent"
                border.color: Theme.accent
            }

            delegate: Rectangle {
                id: fileRow

                required property var modelData
                required property int index
                readonly property bool selected: pane.selection.has(modelData.path)
                width: localFileList.width
                height: pane.compactRows ? 34 : 48
                radius: Theme.radiusSmall
                color: selected ? Theme.withAlpha(Theme.accent, 0.13) : rowAction.hovered ? Theme.controlHover : Theme.controlBackground
                border.color: pane.workspacePage?.dropHighlightPath === modelData.path || externalFileDrop.hoveredDirectory === modelData.path ? Theme.accent : rowAction.visualFocus ? Theme.focus : Theme.border

                function focusRow(reason) {
                    rowAction.forceActiveFocus(reason);
                }

                function selectHere(modifiers) {
                    focusRow(Qt.MouseFocusReason);
                    pane.selectRow(index, modifiers);
                }

                function openEntry() {
                    if (modelData.directory)
                        pane.fileBrowser.navigate(modelData.path);
                    else
                        pane.fileBrowser.openPath(modelData.path);
                }

                RowLayout {
                    id: rowContents

                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 8
                    spacing: 8

                    AppIcon {
                        Layout.preferredWidth: 16
                        Layout.preferredHeight: 16
                        name: fileRow.modelData.directory ? "folder" : "file"
                        color: fileRow.modelData.directory ? Theme.accent : Theme.textMuted
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 0

                        Text {
                            Layout.fillWidth: true
                            text: fileRow.modelData.name
                            color: Theme.text
                            elide: Text.ElideMiddle
                            font.family: Theme.uiFont
                            font.pixelSize: Theme.textBody
                        }

                        Text {
                            Layout.fillWidth: true
                            visible: !pane.expandedDetails
                            text: pane.sortColumn === "modified" ? pane.modifiedText(fileRow.modelData) : fileRow.modelData.directory ? qsTr("Directory") : pane.sortColumn === "type" ? (pane.extension(fileRow.modelData) || "—") : pane.sizeText(fileRow.modelData)
                            color: Theme.textMuted
                            elide: Text.ElideRight
                            font.family: Theme.uiFont
                            font.pixelSize: Theme.textCompact
                        }
                    }

                    Text {
                        Layout.preferredWidth: 112
                        visible: pane.expandedDetails
                        text: pane.modifiedText(fileRow.modelData)
                        color: Theme.textMuted
                        font.family: Theme.uiFont
                        font.pixelSize: Theme.textCompact
                        elide: Text.ElideRight
                    }
                    Text {
                        Layout.preferredWidth: 72
                        visible: pane.expandedDetails
                        text: pane.sizeText(fileRow.modelData)
                        color: Theme.textMuted
                        font.family: Theme.uiFont
                        font.pixelSize: Theme.textCompact
                        elide: Text.ElideRight
                    }

                    RowLayout {
                        id: fileActions

                        Layout.preferredWidth: pane.expandedDetails ? pane.detailActionWidth : implicitWidth
                        spacing: 8

                        ActionButton {
                            text: pane.canUpload ? qsTranslate("SftpBrowser", "Upload") : qsTr("Insert")
                            visible: !pane.canCopyLocally && (pane.canUpload || !fileRow.modelData.directory)
                            accessibleName: pane.canUpload ? text : qsTr("Insert local file path")
                            onClicked: {
                                if (pane.canUpload)
                                    pane.uploadRequested(pane.pathsForEntry(fileRow.modelData.path));
                                else
                                    pane.insertRequested(fileRow.modelData.path);
                            }
                        }

                        AppIconButton {
                            objectName: "sftpCopyLocalToOtherPane"
                            visible: pane.canCopyLocally
                            label: qsTranslate("SftpWorkspaceRemotePane", "Copy to other pane")
                            iconName: "copy"
                            onClicked: pane.copyRequested(pane.pathsForEntry(fileRow.modelData.path))
                        }

                        ActionButton {
                            text: fileRow.modelData.directory ? qsTr("Open") : qsTr("System open")
                            accessibleName: fileRow.modelData.directory ? qsTr("Open local directory") : qsTr("Open local file with the system")
                            onClicked: fileRow.openEntry()
                        }
                    }
                }

                ItemDelegate {
                    id: rowAction
                    anchors.fill: parent
                    anchors.rightMargin: fileRow.width - rowContents.x - fileActions.x
                    background: null
                    focusPolicy: Qt.StrongFocus
                    Accessible.name: fileRow.modelData.name
                    onDoubleClicked: fileRow.openEntry()
                    Keys.onReturnPressed: fileRow.openEntry()
                    Keys.onPressed: event => pane.handleSelectionKey(event)

                    TapHandler {
                        acceptedButtons: Qt.RightButton
                        readonly property bool isArchive: typeof pane.fileBrowser?.beginExtraction === "function" && !fileRow.modelData.directory && localArchiveDialog.isExtractableName(fileRow.modelData.name)
                        enabled: pane.canDuplicate || isArchive
                        onTapped: {
                            entryMenu.paths = pane.pathsForEntry(fileRow.modelData.path);
                            entryMenu.sourceDirectory = pane.directoryPath;
                            entryMenu.sourceBrowser = pane.fileBrowser;
                            entryMenu.archivePath = isArchive ? fileRow.modelData.path : "";
                            entryMenu.archiveName = isArchive ? fileRow.modelData.name : "";
                            entryMenu.pasteDirectory = fileRow.modelData.directory ? fileRow.modelData.path : pane.directoryPath;
                            entryMenu.entryName = fileRow.modelData.name;
                            if (!pane.canDuplicate && entryMenu.paths.length !== 1)
                                return;
                            entryMenu.popup();
                        }
                    }

                    DragHandler {
                        enabled: !!pane.workspacePage?.transferEndpoint
                        acceptedDevices: PointerDevice.Mouse
                        target: null
                        cursorShape: Qt.DragCopyCursor
                        onGrabChanged: (transition, point) => {
                            if (transition === PointerDevice.GrabExclusive)
                                pane.workspacePage.beginFileDrag(pane.pathsForEntry(fileRow.modelData.path));
                            else if (transition === PointerDevice.UngrabExclusive || transition === PointerDevice.CancelGrabExclusive)
                                pane.workspacePage.endFileDrag(point.scenePosition, transition === PointerDevice.CancelGrabExclusive);
                        }
                        onActiveTranslationChanged: pane.workspacePage?.updateFileDrag(centroid.scenePosition)
                    }

                    TapHandler {
                        acceptedButtons: Qt.LeftButton
                        acceptedModifiers: Qt.NoModifier
                        onTapped: fileRow.selectHere(Qt.NoModifier)
                    }
                    TapHandler {
                        acceptedButtons: Qt.LeftButton
                        acceptedModifiers: Qt.ControlModifier
                        onTapped: fileRow.selectHere(Qt.ControlModifier)
                    }
                    TapHandler {
                        acceptedButtons: Qt.LeftButton
                        acceptedModifiers: Qt.ShiftModifier
                        onTapped: fileRow.selectHere(Qt.ShiftModifier)
                    }
                    TapHandler {
                        acceptedButtons: Qt.LeftButton
                        acceptedModifiers: Qt.ControlModifier | Qt.ShiftModifier
                        onTapped: fileRow.selectHere(Qt.ControlModifier | Qt.ShiftModifier)
                    }
                }
            }

            ScrollBar.vertical: ScrollBar {}
        }

        StatePanel {
            Layout.alignment: Qt.AlignCenter
            visible: !pane.fileBrowser.busy && pane.fileBrowser.entries.length === 0 && pane.fileBrowser.error.length === 0
            kind: "empty"
            heading: qsTr("This directory is empty")
            description: qsTr("Navigate to another local folder or refresh the listing.")
        }

        BusyIndicator {
            Layout.alignment: Qt.AlignCenter
            visible: pane.fileBrowser.busy
            running: visible
        }
    }
}
