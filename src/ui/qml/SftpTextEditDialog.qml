pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var session: null
    property var sourceSession: null
    property string filename: ""
    property string baseline: ""
    property string errorReason: ""
    property bool loading: false
    property bool loaded: false
    property bool saving: false
    property bool connected: false
    readonly property bool sourceAvailable: !!sourceSession && sourceSession === session && connected
    readonly property bool modified: loaded && editor.text !== baseline

    function present(path, name) {
        if (visible || !session)
            return;
        sourceSession = session;
        if (!sourceSession.beginTextEdit(path)) {
            sourceSession = null;
            return;
        }
        filename = name;
        editor.text = "";
        baseline = "";
        errorReason = "";
        loaded = false;
        loading = true;
        saving = false;
        connected = true;
        open();
    }

    function save() {
        if (!modified || saving || !sourceAvailable)
            return;
        saving = true;
        errorReason = "";
        if (!sourceSession.saveTextEdit(editor.text)) {
            saving = false;
            errorReason = "failed";
        }
    }

    function requestDismiss() {
        if (saving)
            return;
        if (modified)
            discardPrompt.openFrom(editor);
        else
            close();
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(780, (parent ? parent.width : 780) - 32)
    height: Math.min(560, (parent ? parent.height : 560) - 32)
    modal: true
    focus: true
    closePolicy: Popup.NoAutoClose
    enter: MotionEnter {}
    exit: MotionExit {}

    Component.onDestruction: sourceSession?.closeTextEdit()
    onAboutToHide: {
        sourceSession?.closeTextEdit();
        sourceSession = null;
    }
    onClosed: {
        editor.text = "";
        baseline = "";
        filename = "";
    }

    Shortcut {
        sequence: "Esc"
        enabled: dialog.opened && !discardPrompt.visible && !dialog.saving
        onActivated: dialog.requestDismiss()
    }
    Shortcut {
        sequence: "Ctrl+S"
        enabled: dialog.opened && !discardPrompt.visible && dialog.modified && dialog.sourceAvailable && !dialog.saving
        onActivated: dialog.save()
    }

    Connections {
        target: dialog.sourceSession

        function onTextEditReady(text) {
            dialog.baseline = text;
            editor.text = text;
            dialog.loaded = true;
            dialog.loading = false;
            editor.forceActiveFocus();
        }
        function onTextEditSaved() {
            dialog.saving = false;
            dialog.close();
        }
        function onTextEditFailed(reason) {
            dialog.errorReason = reason;
            dialog.loading = false;
            dialog.saving = false;
        }
        function onRunningChanged(running) {
            if (!running) {
                dialog.connected = false;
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
        Accessible.role: Accessible.Dialog
        Accessible.name: qsTr("Edit remote text")

        BusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            visible: dialog.loading
            running: visible
        }

        StatusMessage {
            Layout.fillWidth: true
            visible: text.length > 0
            kind: "error"
            text: !dialog.sourceAvailable ? qsTr("The original connection is no longer available.") : dialog.errorReason === "changed" ? qsTr("The remote file changed. Your draft has not been saved.") : dialog.errorReason === "unsupported" ? qsTr("This file cannot be edited as UTF-8 text.") : dialog.errorReason === "too-large" ? qsTr("The edited text exceeds 64 KiB.") : dialog.errorReason === "failed" ? qsTr("The remote file could not be saved or opened.") : ""
        }

        ScrollView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            TextArea {
                id: editor

                objectName: "sftpTextDraft"
                readOnly: !dialog.loaded || dialog.saving
                selectByMouse: true
                textFormat: TextEdit.PlainText
                wrapMode: TextEdit.NoWrap
                font.family: "monospace"
                color: Theme.text
                Accessible.name: qsTr("Remote text draft")
            }
        }

        RowLayout {
            Layout.alignment: Qt.AlignRight
            ActionButton {
                objectName: "sftpEditClose"
                text: qsTr("Close editor")
                enabled: !dialog.saving
                onClicked: dialog.requestDismiss()
            }
            ActionButton {
                objectName: "sftpEditSave"
                text: dialog.saving ? qsTr("Saving…") : qsTr("Save")
                enabled: dialog.modified && dialog.sourceAvailable && !dialog.saving
                onClicked: dialog.save()
            }
        }
    }

    ConfirmationDialog {
        id: discardPrompt

        objectName: "sftpEditDiscardPrompt"
        parent: Overlay.overlay
        heading: qsTr("Discard unsaved changes?")
        acceptText: qsTr("Discard")
        acceptObjectName: "sftpEditDiscard"
        rejectObjectName: "sftpEditKeepEditing"
        destructive: true
        onAccepted: {
            close();
            dialog.close();
        }
    }
}
