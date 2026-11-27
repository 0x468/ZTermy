pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var session: null
    property var cutSession: session
    property bool localCutEnabled: false
    property bool localTarget: false
    property var transferController: null
    property var recoveryPaths: []
    property var internalClipboard: SftpInternalClipboard
    property string directory: ""
    property bool ready: false
    property var ownerSession: null
    property string ownerDirectory: ""
    property string ownerLabel: ""
    property string targetDirectory: ""
    property var entries: []
    property bool enqueueFailed: false
    property var fileClipboard: null
    property var pendingRead: null
    readonly property bool originAvailable: ready && !!ownerSession && ownerSession === session && ownerDirectory === directory
    required property var enqueueUpload
    property var enqueueCopy: null
    signal readFailed(string errorCode)
    signal directoryMoved

    function acceptsShortcut(event) {
        return ready && event.modifiers === Qt.ControlModifier && (event.key === Qt.Key_V || ((cutSession || localCutEnabled) && event.key === Qt.Key_X) || (enqueueCopy && event.key === Qt.Key_C));
    }

    function handleShortcut(event, model, currentIndex, label) {
        if (!acceptsShortcut(event))
            return;
        event.accepted = true;
        if (event.isAutoRepeat)
            return;
        if (event.key === Qt.Key_V) {
            requestPaste(targetForSelection(model, currentIndex), label);
        } else {
            const entry = model?.entry(currentIndex);
            const paths = model?.selectedCount > 0 ? model.selectedPaths() : entry?.name !== ".." && entry?.remotePath ? [entry.remotePath] : [];
            if (event.key === Qt.Key_C)
                captureCopy(paths);
            else
                captureCut(paths);
        }
    }

    function captureCut(paths) {
        if (!ready || !(cutSession || localCutEnabled) || !paths.length)
            return;
        readFailed(internalClipboard.captureCut(session, cutSession, directory, paths) ? "" : "cut-rejected");
    }

    function captureCopy(paths) {
        if (!ready || !session || !paths.length)
            return;
        readFailed(internalClipboard.captureCopy(session, cutSession, directory, paths) ? "" : "copy-rejected");
    }

    function requestPaste(target, label) {
        if (!ready || !target || visible)
            return false;
        const result = internalClipboard.pasteCut(cutSession, target, session, transferController);
        if (result === "native") {
            readFailed("");
            return requestUpload(target, label);
        }
        if (result === "copy") {
            const selection = internalClipboard.copySelection();
            const queued = selection.owner && enqueueCopy && enqueueCopy(selection.owner, selection.directory, target, selection.paths);
            readFailed(queued ? "" : "copy-rejected");
            return !!queued;
        }
        readFailed(result);
        return !result;
    }

    function targetForSelection(model, currentIndex) {
        const entry = model?.selectedCount === 1 ? model.entry(currentIndex) : null;
        return entry?.selected && entry.name !== ".." && entry.entryType === "directory" ? entry.remotePath : directory;
    }

    function messageForError(code) {
        if (!code)
            return "";
        if (code === "copy-rejected")
            return qsTr("Could not queue the file copy.");
        if (code === "cut-expired")
            return qsTr("The source of these clipboard files is no longer available.");
        if (code === "cut-endpoint")
            return qsTr("Paste cut files within the same connection.");
        if (code === "cut-pending")
            return qsTr("A move is already in progress.");
        if (code === "cut-rejected")
            return qsTr("Cannot move the selected files here.");
        if (code === "cut-incomplete")
            return qsTr("Some files could not be moved.");
        if (code === "cut-recovery")
            return qsTr("Move interrupted. Recover the source from: %1").arg(recoveryPaths.join(", "));
        if (code === "empty")
            return qsTr("The clipboard contains no files.");
        if (code === "limit")
            return qsTr("There are too many clipboard files for one upload.");
        return qsTr("Could not read files from the clipboard.");
    }

    function requestUpload(target, label) {
        if (!fileClipboard || !ready || !session || !target || visible || pendingRead)
            return false;
        pendingRead = {
            session,
            parent: directory,
            target,
            label
        };
        if (fileClipboard.requestRead())
            return true;
        pendingRead = null;
        return false;
    }

    Connections {
        target: dialog.internalClipboard

        function onCutFinished(owner, source, target, complete) {
            if (!dialog.ready || !owner || owner !== dialog.cutSession || (dialog.directory !== source && dialog.directory !== target))
                return;
            dialog.readFailed(complete ? "" : "cut-incomplete");
            dialog.directoryMoved();
        }

        function onCrossCutFinished(owner, directory, complete, paths) {
            if (!owner || owner !== dialog.session)
                return;
            dialog.recoveryPaths = Array.from(paths);
            dialog.readFailed(paths.length ? "cut-recovery" : complete ? "" : "cut-incomplete");
            if (dialog.ready && directory === dialog.directory)
                dialog.directoryMoved();
        }
    }

    Connections {
        target: dialog.fileClipboard

        function onFilesReady(files, errorCode) {
            const request = dialog.pendingRead;
            dialog.pendingRead = null;
            if (!request || !dialog.ready || request.session !== dialog.session || request.parent !== dialog.directory)
                return;
            if (!files.length) {
                dialog.readFailed(errorCode || "empty");
                return;
            }
            dialog.present(files, request.session, request.parent, request.target, request.label);
        }
    }

    function present(files, origin, parentDirectory, target, label) {
        if (visible || !ready || !origin || origin !== session || parentDirectory !== directory || !target || !files.length)
            return false;
        ownerSession = origin;
        ownerDirectory = parentDirectory;
        ownerLabel = label || "";
        targetDirectory = target;
        entries = Array.from(files, file => ({
                    label: file.label,
                    url: file.url
                }));
        enqueueFailed = false;
        open();
        return true;
    }

    function submit() {
        if (!opened || !originAvailable)
            return;
        const upload = dialog.enqueueUpload;
        if (!upload(ownerSession, targetDirectory, entries.map(entry => entry.url))) {
            enqueueFailed = true;
            return;
        }
        close();
    }

    anchors.centerIn: Overlay.overlay
    title: localTarget ? qsTr("Copy clipboard files?") : qsTr("Upload clipboard files?")
    width: Math.min(460, (parent ? parent.width : 460) - 24)
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    enter: MotionEnter {}
    exit: MotionExit {}
    onOpened: cancelButton.forceActiveFocus(Qt.TabFocusReason)
    onClosed: {
        ownerSession = null;
        entries = [];
    }

    background: AppSurface {
        elevation: 3
        border.color: Theme.borderStrong
    }
    contentItem: ColumnLayout {
        spacing: 8

        Label {
            objectName: "sftpClipboardDestination"
            Layout.fillWidth: true
            text: dialog.localTarget ? qsTr("Copy to %1").arg(dialog.targetDirectory) : dialog.ownerLabel ? qsTr("Upload to %1: %2").arg(dialog.ownerLabel).arg(dialog.targetDirectory) : qsTr("Upload to %1").arg(dialog.targetDirectory)
            textFormat: Text.PlainText
            wrapMode: Text.WrapAnywhere
            color: Theme.text
        }

        ListView {
            id: fileList

            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(contentHeight, 140)
            clip: true
            model: dialog.entries
            delegate: Label {
                required property var modelData
                width: fileList.width
                height: 27
                text: modelData.label
                textFormat: Text.PlainText
                elide: Text.ElideMiddle
                color: Theme.text
            }
            ScrollBar.vertical: ScrollBar {}
        }

        StatusMessage {
            Layout.fillWidth: true
            kind: "error"
            text: dialog.localTarget ? (!dialog.originAvailable ? qsTr("The original copy destination is no longer active.") : dialog.enqueueFailed ? qsTr("Could not queue the file copy.") : "") : (!dialog.originAvailable ? qsTr("The original upload destination is no longer active.") : dialog.enqueueFailed ? qsTr("Could not queue the upload.") : "")
        }

        RowLayout {
            Layout.alignment: Qt.AlignRight

            ActionButton {
                id: cancelButton

                objectName: "sftpClipboardCancel"
                text: qsTranslate("SftpBrowser", "Cancel")
                onClicked: dialog.close()
            }
            ActionButton {
                objectName: "sftpClipboardUpload"
                text: dialog.localTarget ? qsTr("Copy") : qsTr("Upload")
                variant: "primary"
                enabled: dialog.originAvailable
                onClicked: dialog.submit()
            }
        }
    }
}
