pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Rectangle {
    id: pane

    required property var fileBrowser
    property bool canUpload: false
    property bool canCopyLocally: false
    signal insertRequested(string path)
    signal uploadRequested(string path)
    signal copyRequested(string path)

    function focusPath() {
        pathField.forceActiveFocus(Qt.ShortcutFocusReason);
        pathField.selectAll();
        return true;
    }

    color: Theme.contentBackground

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
        }

        StatusMessage {
            Layout.fillWidth: true
            text: pane.fileBrowser.error
            kind: "error"
        }

        ListView {
            id: localFileList

            objectName: "localFileList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 4
            model: pane.fileBrowser.entries

            delegate: Rectangle {
                id: fileRow

                required property var modelData
                width: localFileList.width
                height: 48
                radius: Theme.radiusSmall
                color: rowAction.hovered ? Theme.controlHover : Theme.controlBackground
                border.color: Theme.border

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
                                    pane.uploadRequested(fileRow.modelData.path);
                                else
                                    pane.insertRequested(fileRow.modelData.path);
                            }
                        }

                        AppIconButton {
                            objectName: "sftpCopyLocalToOtherPane"
                            visible: pane.canCopyLocally
                            label: qsTranslate("SftpWorkspaceRemotePane", "Copy to other pane")
                            iconName: "copy"
                            onClicked: pane.copyRequested(fileRow.modelData.path)
                        }

                        ActionButton {
                            text: fileRow.modelData.directory ? qsTr("Open") : qsTr("System open")
                            accessibleName: fileRow.modelData.directory ? qsTr("Open local directory") : qsTr("Open local file with the system")
                            onClicked: {
                                if (fileRow.modelData.directory)
                                    pane.fileBrowser.navigate(fileRow.modelData.path);
                                else
                                    pane.fileBrowser.openPath(fileRow.modelData.path);
                            }
                        }
                    }
                }

                KeyboardAction {
                    id: rowAction
                    anchors.fill: parent
                    anchors.rightMargin: fileRow.width - rowContents.x - fileActions.x
                    accessibleName: fileRow.modelData.name
                    onActivated: {
                        if (fileRow.modelData.directory)
                            pane.fileBrowser.navigate(fileRow.modelData.path);
                        else
                            pane.insertRequested(fileRow.modelData.path);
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
