pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Popup {
    id: control

    property string mode: ""
    property string heading: ""
    property string inputPlaceholder: qsTranslate("SftpBrowser", "Name")
    property string acceptLabel: control.mode === "rename" ? qsTranslate("SftpBrowser", "Rename") : qsTranslate("SftpBrowser", "Create")
    property string errorMessage: ""
    property var directorySuggestions: []
    signal nameSubmitted(string name)

    function present(mode, heading, value, directories) {
        control.mode = mode;
        control.heading = heading;
        nameField.text = value;
        directorySuggestions = directories ?? [];
        errorMessage = "";
        open();
    }

    function submit() {
        if (nameField.text.trim().length > 0)
            nameSubmitted(nameField.text);
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(340, parent ? parent.width - 24 : 340)
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    padding: 14
    enter: MotionEnter {}
    exit: MotionExit {}

    onOpened: {
        nameField.forceActiveFocus(Qt.TabFocusReason);
        nameField.selectAll();
    }

    background: Rectangle {
        radius: Theme.radiusControl
        color: Theme.raisedBackground
        border.color: Theme.border
    }

    contentItem: ColumnLayout {
        spacing: 10

        Text {
            Layout.fillWidth: true
            text: control.heading
            color: Theme.text
            font.family: Theme.uiFont
            font.pixelSize: Theme.textBody + 2
            font.weight: Font.DemiBold
        }

        AppTextField {
            id: nameField

            objectName: "sftpEntryNameInput"
            Layout.fillWidth: true
            placeholderText: control.inputPlaceholder
            accessibleName: control.heading
            onTextEdited: control.errorMessage = ""
            onAccepted: control.submit()
        }

        AppComboBox {
            objectName: "sftpMoveDestinationSuggestions"
            Layout.fillWidth: true
            visible: control.mode === "move" && control.directorySuggestions.length > 0
            model: control.directorySuggestions
            currentIndex: -1
            displayText: qsTr("Choose a listed folder")
            accessibleName: displayText
            onActivated: index => {
                nameField.text = model[index];
                control.errorMessage = "";
                currentIndex = -1;
                nameField.forceActiveFocus(Qt.TabFocusReason);
            }
        }

        StatusMessage {
            Layout.fillWidth: true
            kind: "error"
            text: control.errorMessage
        }

        RowLayout {
            Layout.fillWidth: true
            Item {
                Layout.fillWidth: true
            }
            ActionButton {
                text: qsTranslate("SftpBrowser", "Cancel")
                onClicked: control.close()
            }
            ActionButton {
                text: control.acceptLabel
                variant: "primary"
                enabled: nameField.text.trim().length > 0
                onClicked: control.submit()
            }
        }
    }
}
