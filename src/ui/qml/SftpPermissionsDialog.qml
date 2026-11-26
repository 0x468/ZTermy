pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var target: null
    property bool available: true
    property var sourceTarget: null
    property string path: ""
    property string filename: ""
    property int initialMode: 0
    property bool rejected: false
    readonly property bool sourceAvailable: !!sourceTarget && sourceTarget === target && available
    readonly property int mode: modeField.acceptableInput ? parseInt(modeField.text, 8) : initialMode

    function setBit(bit, enabled) {
        modeField.text = (enabled ? mode | bit : mode & ~bit).toString(8).padStart(3, "0");
    }

    function present(entryPath, name, permissions) {
        if (visible || !target || !available)
            return;
        sourceTarget = target;
        path = entryPath;
        filename = name;
        initialMode = permissions & 511;
        modeField.text = initialMode.toString(8).padStart(3, "0");
        rejected = false;
        open();
    }

    function applyMode() {
        if (!sourceAvailable || !modeField.acceptableInput || mode === initialMode)
            return;
        if (!sourceTarget.setEntryMode(path, mode))
            rejected = true;
        else
            close();
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(440, (parent ? parent.width : 440) - 24)
    modal: true
    focus: true
    padding: 16
    closePolicy: Popup.CloseOnEscape
    enter: MotionEnter {}
    exit: MotionExit {}
    onOpened: modeField.forceActiveFocus()
    onClosed: sourceTarget = null

    background: AppSurface {
        elevation: 3
        border.color: Theme.borderStrong
    }

    contentItem: ColumnLayout {
        spacing: 10
        Accessible.role: Accessible.Dialog
        Accessible.name: qsTr("Permissions")

        Label {
            Layout.fillWidth: true
            text: dialog.filename
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.text
        }

        Repeater {
            model: [qsTr("Owner"), qsTr("Group"), qsTr("Others")]
            delegate: RowLayout {
                id: group

                required property string modelData
                required property int index
                Layout.fillWidth: true

                Label {
                    Layout.fillWidth: true
                    text: group.modelData
                    color: Theme.text
                }

                Repeater {
                    model: [qsTr("Read"), qsTr("Write"), qsTr("Execute")]
                    delegate: AppCheckBox {
                        required property string modelData
                        required property int index
                        readonly property int bit: 1 << ((2 - group.index) * 3 + 2 - index)
                        text: modelData
                        checked: (dialog.mode & bit) !== 0
                        enabled: dialog.sourceAvailable
                        onToggled: dialog.setBit(bit, checked)
                    }
                }
            }
        }

        AppTextField {
            id: modeField

            objectName: "sftpPermissionsOctal"
            Layout.fillWidth: true
            accessibleName: qsTr("Octal permissions")
            enabled: dialog.sourceAvailable
            maximumLength: 3
            validator: RegularExpressionValidator {
                regularExpression: /^[0-7]{3}$/
            }
            onAccepted: dialog.applyMode()
        }

        StatusMessage {
            Layout.fillWidth: true
            visible: text.length > 0
            kind: "error"
            text: !dialog.sourceAvailable ? qsTranslate("SftpTextEditDialog", "The original connection is no longer available.") : dialog.rejected ? qsTranslate("ztermy::AppController", "The remote file operation failed.") : ""
        }

        RowLayout {
            Layout.alignment: Qt.AlignRight

            ActionButton {
                text: qsTr("Cancel")
                onClicked: dialog.close()
            }

            ActionButton {
                objectName: "sftpPermissionsApply"
                text: qsTr("Apply")
                enabled: dialog.sourceAvailable && modeField.acceptableInput && dialog.mode !== dialog.initialMode
                onClicked: dialog.applyMode()
            }
        }
    }
}
