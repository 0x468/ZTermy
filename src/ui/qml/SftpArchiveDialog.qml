pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var session: null
    property bool localSource: false
    property string directory: ""
    property var ownerSession: null
    property string ownerDirectory: ""
    property var sources: []
    property string extractSource: ""
    property double requestId: 0
    property bool cancelling: false
    property string errorReason: ""
    readonly property bool busy: requestId !== 0
    readonly property bool extracting: extractSource.length > 0
    readonly property bool sourceAvailable: !!ownerSession && ownerSession === session && (!localSource || directory === ownerDirectory)
    readonly property string suffix: [".tar.gz", ".zip", ".tar"][formatBox.currentIndex] ?? ".tar.gz"
    signal archiveCreated

    function parentPath(path) {
        return path.substring(0, path.lastIndexOf("/")) || "/";
    }

    function canArchive(paths) {
        if (!session || paths.length === 0)
            return false;
        const parentPath = dialog.parentPath(paths[0]);
        return Array.from(paths).every(path => path !== "/" && dialog.parentPath(path) === parentPath);
    }

    function present(paths, filename) {
        if (visible || !canArchive(paths))
            return;
        captureOwner();
        extractSource = "";
        sources = Array.from(paths);
        formatBox.currentIndex = 0;
        nameField.text = (paths.length === 1 ? filename : qsTr("Archive")) + suffix;
        open();
    }

    function isExtractableName(name) {
        return /^.+\.(?:tar\.gz|tgz|zip|tar)$/i.test(name);
    }

    function presentExtraction(path, filename) {
        if (visible || !session || !path || !isExtractableName(filename))
            return;
        captureOwner();
        extractSource = path;
        sources = [];
        nameField.text = filename.replace(/\.(?:tar\.gz|tgz|zip|tar)$/i, "");
        open();
    }

    function captureOwner() {
        ownerSession = session;
        ownerDirectory = directory;
        errorReason = "";
        cancelling = false;
    }

    function nameWithFormat(name) {
        const stem = name.trim().replace(/\.(?:tar\.gz|zip|tar)$/i, "");
        return stem.length > 0 ? stem + suffix : "";
    }

    function submit() {
        if (busy || !sourceAvailable || nameField.text.trim().length === 0)
            return;
        const id = extracting ? ownerSession.beginExtraction(extractSource, nameField.text.trim()) : ownerSession.beginArchive(sources, nameWithFormat(nameField.text));
        if (!id) {
            errorReason = "invalid";
            return;
        }
        errorReason = "";
        cancelling = false;
        requestId = id;
    }

    function dismiss() {
        if (!busy) {
            close();
        } else if (!cancelling && ownerSession) {
            cancelling = true;
            ownerSession.cancelArchive(requestId);
        }
    }

    function statusText() {
        if (!sourceAvailable)
            return localSource ? qsTr("The original folder is no longer active.") : qsTranslate("SftpExternalEditDialog", "The original connection is no longer available.");
        switch (errorReason) {
        case "exists":
            return qsTr("An item with that name already exists.");
        case "cancelled":
            return extracting ? qsTr("Extraction cancelled.") : qsTr("Archive creation cancelled.");
        case "changed":
            return qsTr("A selected file changed during archiving.");
        case "local":
            return qsTr("Could not write the temporary archive on this computer.");
        case "local-extract":
            return qsTr("Could not extract the archive into the local folder.");
        case "compression-unavailable":
            return qsTr("Compression is unavailable on this computer. Choose TAR to continue.");
        case "compression-failed":
            return qsTr("Could not compress the temporary archive.");
        case "invalid":
            return extracting ? qsTr("Check the destination folder name.") : qsTr("Check the archive name and select items from the same folder.");
        case "invalid-archive":
            return qsTr("The archive could not be read.");
        case "unsafe-archive":
            return qsTr("This archive contains unsafe paths or unsupported items.");
        case "archive-limit":
            return qsTr("This archive exceeds the extraction limits.");
        case "remote":
            return extracting ? qsTr("Could not extract the archive on the remote host.") : qsTr("Could not create the archive on the remote host.");
        default:
            return "";
        }
    }

    anchors.centerIn: Overlay.overlay
    title: extracting ? qsTr("Extract archive") : qsTr("Create archive")
    width: Math.min(440, (parent ? parent.width : 440) - 24)
    modal: true
    focus: true
    closePolicy: Popup.NoAutoClose
    enter: MotionEnter {}
    exit: MotionExit {}
    onOpened: {
        nameField.forceActiveFocus(Qt.TabFocusReason);
        nameField.selectAll();
    }
    onClosed: {
        ownerSession = null;
        requestId = 0;
    }
    Component.onDestruction: {
        if (busy)
            ownerSession?.cancelArchive(requestId);
    }

    Shortcut {
        sequence: "Esc"
        enabled: dialog.opened
        onActivated: dialog.dismiss()
    }

    Connections {
        target: dialog.ownerSession

        function onArchiveFinished(id, reason) {
            if (id !== dialog.requestId)
                return;
            dialog.requestId = 0;
            dialog.cancelling = false;
            dialog.errorReason = reason;
            if (reason === "") {
                if (dialog.sourceAvailable && dialog.directory === dialog.ownerDirectory)
                    dialog.archiveCreated();
                dialog.close();
            }
        }
    }

    Connections {
        target: dialog.localSource ? null : dialog.ownerSession

        function onRunningChanged(running) {
            if (!running) {
                dialog.requestId = 0;
                dialog.cancelling = false;
                dialog.ownerSession = null;
            }
        }
    }

    onOwnerSessionChanged: {
        if (!ownerSession)
            requestId = 0;
    }

    background: AppSurface {
        elevation: 3
        border.color: Theme.borderStrong
    }
    contentItem: ColumnLayout {
        spacing: 8
        AppTextField {
            id: nameField

            objectName: "sftpTarNameField"
            Layout.fillWidth: true
            enabled: !dialog.busy && dialog.sourceAvailable
            accessibleName: qsTranslate("SftpBrowser", "Name")
            onAccepted: dialog.submit()
        }
        AppComboBox {
            id: formatBox

            objectName: "sftpArchiveFormat"
            Layout.fillWidth: true
            visible: !dialog.extracting
            model: ["TAR.GZ", "ZIP", "TAR"]
            accessibleName: qsTr("Archive format")
            enabled: !dialog.busy && dialog.sourceAvailable
            onActivated: nameField.text = dialog.nameWithFormat(nameField.text)
        }
        ProgressBar {
            Layout.fillWidth: true
            visible: dialog.busy
            indeterminate: dialog.busy
        }
        StatusMessage {
            Layout.fillWidth: true
            kind: dialog.errorReason === "cancelled" ? "info" : "error"
            text: dialog.statusText()
        }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            ActionButton {
                objectName: "sftpTarCancel"
                text: dialog.cancelling ? qsTr("Cancelling…") : qsTranslate("SftpBrowser", "Cancel")
                enabled: !dialog.cancelling
                onClicked: dialog.dismiss()
            }
            ActionButton {
                objectName: "sftpTarCreate"
                text: dialog.extracting ? qsTr("Extract") : qsTranslate("SftpBrowser", "Create")
                variant: "primary"
                enabled: !dialog.busy && dialog.sourceAvailable && nameField.text.trim().length > 0
                onClicked: dialog.submit()
            }
        }
    }
}
