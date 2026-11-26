pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var session: null
    property var sourceSession: null
    property string filename: ""
    property string localPath: ""
    property string errorReason: ""
    property bool chooseApplication: false
    property bool loading: false
    property bool saving: false
    property bool connected: false
    property bool saved: false
    property bool ownsDraft: false
    readonly property bool sourceAvailable: connected && !!sourceSession && sourceSession === session

    function present(path, name, choose) {
        if (visible || !session)
            return;
        sourceSession = session;
        filename = name;
        localPath = "";
        errorReason = "";
        saved = false;
        saving = false;
        connected = true;
        chooseApplication = choose;
        loading = sourceSession.beginExternalEdit(path);
        ownsDraft = loading;
        if (!loading)
            errorReason = "failed";
        open();
    }

    function launch() {
        if (sourceAvailable && localPath.length > 0)
            errorReason = sourceSession.launchExternalEdit(chooseApplication) ? "" : "open-failed";
    }

    function upload() {
        if (!sourceAvailable || localPath.length === 0 || saving)
            return;
        saved = false;
        errorReason = "";
        saving = sourceSession.uploadExternalEdit();
        if (!saving)
            errorReason = "failed";
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(500, (parent ? parent.width : 500) - 24)
    modal: true
    focus: true
    closePolicy: Popup.NoAutoClose
    enter: MotionEnter {}
    exit: MotionExit {}

    Component.onDestruction: {
        if (ownsDraft)
            sourceSession?.closeExternalEdit();
    }
    onAboutToHide: {
        if (ownsDraft)
            sourceSession?.closeExternalEdit();
        ownsDraft = false;
        sourceSession = null;
    }
    Shortcut {
        sequence: "Esc"
        enabled: dialog.opened && !dialog.saving
        onActivated: dialog.close()
    }

    Connections {
        target: dialog.ownsDraft ? dialog.sourceSession : null

        function onExternalEditReady(path) {
            dialog.localPath = path;
            dialog.loading = false;
            if (dialog.visible)
                dialog.launch();
        }
        function onExternalEditSaved() {
            dialog.saving = false;
            dialog.saved = true;
        }
        function onExternalEditFailed(reason) {
            if (dialog.loading)
                dialog.ownsDraft = false;
            dialog.loading = false;
            dialog.saving = false;
            dialog.errorReason = reason;
        }
        function onRunningChanged(running) {
            if (!running) {
                dialog.connected = false;
                dialog.ownsDraft = false;
                dialog.loading = false;
                dialog.saving = false;
            }
        }
    }

    background: AppSurface {
        elevation: 3
        border.color: Theme.borderStrong
    }
    header: Label {
        text: dialog.filename
        textFormat: Text.PlainText
        elide: Text.ElideRight
        padding: 12
        color: Theme.text
    }
    contentItem: ColumnLayout {
        spacing: 8
        StatusMessage {
            Layout.fillWidth: true
            visible: text.length > 0
            kind: dialog.saved && dialog.sourceAvailable ? "success" : "error"
            text: !dialog.sourceAvailable ? qsTr("The original connection is no longer available.") : dialog.errorReason === "changed" ? qsTr("The remote file changed. Your local copy was kept.") : dialog.errorReason === "blocked" ? qsTr("Windows did not allow opening this remote file.") : dialog.errorReason === "open-failed" ? qsTr("No application opened the local copy.") : dialog.errorReason === "failed" ? qsTr("Could not prepare or upload the local copy.") : dialog.saved ? qsTr("Changes uploaded.") : ""
        }
        BusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            visible: dialog.loading
            running: visible
        }
        TextField {
            Layout.fillWidth: true
            visible: dialog.localPath.length > 0
            readOnly: true
            selectByMouse: true
            text: dialog.localPath
            Accessible.name: qsTr("Local copy")
        }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            ActionButton {
                text: qsTr("Close")
                enabled: !dialog.saving
                onClicked: dialog.close()
            }
            ActionButton {
                objectName: "sftpExternalReopen"
                text: qsTr("Open local copy")
                enabled: dialog.sourceAvailable && dialog.localPath.length > 0 && !dialog.saving
                onClicked: dialog.launch()
            }
            ActionButton {
                objectName: "sftpExternalUpload"
                text: dialog.saving ? qsTr("Uploading…") : qsTr("Upload changes")
                enabled: dialog.sourceAvailable && dialog.localPath.length > 0 && !dialog.saving
                onClicked: dialog.upload()
            }
        }
    }
}
