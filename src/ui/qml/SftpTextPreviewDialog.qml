pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property string filename: ""
    property string content: ""
    property string status: ""
    property bool loading: false
    property var session: null
    property var previewConnection: null

    function present(path, name) {
        if (!session)
            return;
        previewConnection = session;
        filename = name;
        content = "";
        status = "";
        loading = true;
        if (previewConnection.requestPreview(path))
            open();
        else
            previewConnection = null;
    }

    onSessionChanged: close()
    onAboutToHide: {
        previewConnection?.cancelPreview();
        previewConnection = null;
    }
    onClosed: content = ""

    Connections {
        target: dialog.previewConnection

        function onPreviewReady(text, truncated) {
            dialog.loading = false;
            dialog.content = text;
            dialog.status = truncated ? qsTr("Showing the first 64 KiB.") : "";
        }
        function onPreviewFailed() {
            dialog.loading = false;
            dialog.status = qsTr("Could not preview this file as UTF-8 text.");
        }
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(720, (parent ? parent.width : 720) - 40)
    height: Math.min(520, (parent ? parent.height : 520) - 40)
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    enter: MotionEnter {}
    exit: MotionExit {}

    header: Label {
        text: dialog.filename
        textFormat: Text.PlainText
        elide: Text.ElideRight
        padding: 12
        color: Theme.text
    }

    background: AppSurface {
        elevation: 3
        border.color: Theme.borderStrong
    }

    contentItem: ColumnLayout {
        spacing: 8
        Accessible.role: Accessible.Dialog
        Accessible.name: dialog.filename
        BusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            visible: dialog.loading
            running: visible
        }
        Text {
            Layout.fillWidth: true
            visible: dialog.status.length > 0
            text: dialog.status
            color: Theme.textMuted
            wrapMode: Text.WordWrap
        }
        ScrollView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            TextArea {
                text: dialog.content
                readOnly: true
                selectByMouse: true
                textFormat: TextEdit.PlainText
                wrapMode: TextEdit.NoWrap
                font.family: "monospace"
                color: Theme.text
                Accessible.name: dialog.filename
            }
        }
        ActionButton {
            Layout.alignment: Qt.AlignRight
            text: qsTr("Close preview")
            onClicked: dialog.close()
        }
    }
}
