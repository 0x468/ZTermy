pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var session: null
    property string directory: ""
    property var ownerSession: null
    property string ownerDirectory: ""
    property var sources: []
    property double requestId: 0
    property bool cancelling: false
    property string errorReason: ""
    readonly property bool busy: requestId !== 0
    readonly property bool sourceAvailable: !!ownerSession && ownerSession === session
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
        ownerSession = session;
        ownerDirectory = directory;
        sources = Array.from(paths);
        errorReason = "";
        cancelling = false;
        formatBox.currentIndex = 0;
        nameField.text = (paths.length === 1 ? filename : qsTr("Archive")) + suffix;
        open();
    }

    function nameWithFormat(name) {
        const stem = name.trim().replace(/\.(?:tar\.gz|zip|tar)$/i, "");
        return stem.length > 0 ? stem + suffix : "";
    }

    function submit() {
        if (busy || !sourceAvailable || nameField.text.trim().length === 0)
            return;
        const id = ownerSession.beginArchive(sources, nameWithFormat(nameField.text));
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

    anchors.centerIn: Overlay.overlay
    title: qsTr("Create archive")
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
            text: !dialog.sourceAvailable ? qsTranslate("SftpExternalEditDialog", "The original connection is no longer available.") : dialog.errorReason === "exists" ? qsTr("An item with that name already exists.") : dialog.errorReason === "cancelled" ? qsTr("Archive creation cancelled.") : dialog.errorReason === "changed" ? qsTr("A selected file changed during archiving.") : dialog.errorReason === "local" ? qsTr("Could not write the temporary archive on this computer.") : dialog.errorReason === "compression-unavailable" ? qsTr("Compression is unavailable on this computer. Choose TAR to continue.") : dialog.errorReason === "compression-failed" ? qsTr("Could not compress the temporary archive.") : dialog.errorReason === "invalid" ? qsTr("Check the archive name and select items from the same folder.") : dialog.errorReason === "remote" ? qsTr("Could not create the archive on the remote host.") : ""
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
                text: qsTranslate("SftpBrowser", "Create")
                variant: "primary"
                enabled: !dialog.busy && dialog.sourceAvailable && nameField.text.trim().length > 0
                onClicked: dialog.submit()
            }
        }
    }
}
