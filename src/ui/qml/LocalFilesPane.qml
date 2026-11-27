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
    property string clipboardReadError: ""
    property var selection: new Set()
    property string selectionAnchor: ""
    readonly property var selectedPaths: Array.from(selection)
    readonly property var entries: fileBrowser?.entries ?? []
    readonly property string directoryPath: fileBrowser?.path ?? ""
    signal insertRequested(string path)
    signal uploadRequested(var paths)
    signal copyRequested(var paths)
    signal duplicateRequested(var paths)

    onDirectoryPathChanged: {
        selection = new Set();
        selectionAnchor = "";
        clipboardReadError = "";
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
        pathField.forceActiveFocus(Qt.ShortcutFocusReason);
        pathField.selectAll();
        return true;
    }

    color: Theme.contentBackground

    AppMenu {
        id: entryMenu

        objectName: "sftpWorkspaceLocalEntryMenu"
        property var paths: []
        property string sourceDirectory: ""
        property var sourceBrowser: null
        property string archivePath: ""
        property string archiveName: ""
        property string pasteDirectory: ""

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
    }

    SftpClipboardUploadDialog {
        id: clipboard

        objectName: "sftpWorkspaceLocalClipboard"
        transferController: pane.workspacePage?.side?.workspace?.controller ?? null
        session: pane.fileBrowser
        cutSession: null
        localCutEnabled: !!transferController
        directory: pane.directoryPath
        ready: pane.visible && pane.canDuplicate && !!pane.enqueueClipboardCopy
        enqueueCopy: pane.enqueueClipboardCopy
        enqueueUpload: () => false
        onReadFailed: code => pane.clipboardReadError = clipboard.messageForError(code)
        onDirectoryMoved: pane.fileBrowser.refresh()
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

            ActionButton {
                text: qsTr("Up")
                iconName: "chevron-up"
                accessibleName: qsTr("Open parent local directory")
                onClicked: pane.fileBrowser.navigateUp()
            }

            AppTextField {
                id: pathField

                objectName: "sftpWorkspaceLocalPath"
                Layout.fillWidth: true
                compact: true
                text: pane.fileBrowser.path
                accessibleName: qsTr("Local directory path")
                selectByMouse: true
                onAccepted: pane.fileBrowser.navigate(text)
                Keys.onEscapePressed: event => {
                    pathField.text = Qt.binding(() => pane.fileBrowser.path);
                    localFileList.forceActiveFocus(Qt.ShortcutFocusReason);
                    event.accepted = true;
                }
            }

            ActionButton {
                text: qsTr("Refresh")
                iconName: "refresh"
                accessibleName: qsTr("Refresh local directory")
                onClicked: pane.fileBrowser.refresh()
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
        }

        StatusMessage {
            Layout.fillWidth: true
            text: pane.fileBrowser.error || pane.clipboardReadError
            kind: "error"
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

            Rectangle {
                parent: localFileList
                anchors.fill: parent
                z: 1
                visible: !!pane.directoryPath && pane.workspacePage?.dropHighlightPath === pane.directoryPath
                color: "transparent"
                border.color: Theme.accent
            }

            delegate: Rectangle {
                id: fileRow

                required property var modelData
                required property int index
                readonly property bool selected: pane.selection.has(modelData.path)
                width: localFileList.width
                height: 48
                radius: Theme.radiusSmall
                color: selected ? Theme.withAlpha(Theme.accent, 0.13) : rowAction.hovered ? Theme.controlHover : Theme.controlBackground
                border.color: pane.workspacePage?.dropHighlightPath === modelData.path ? Theme.accent : rowAction.visualFocus ? Theme.focus : Theme.border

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
                            text: fileRow.modelData.directory ? qsTr("Directory") : qsTr("%1 bytes").arg(fileRow.modelData.size)
                            color: Theme.textMuted
                            elide: Text.ElideRight
                            font.family: Theme.uiFont
                            font.pixelSize: Theme.textCompact
                        }
                    }

                    RowLayout {
                        id: fileActions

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
