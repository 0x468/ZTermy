pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: control

    required property string path
    required property string inputObjectName
    required property string inputLabel
    property bool localPath: false
    property bool editing: false
    readonly property var segments: pathSegments(path)
    readonly property int trailingCount: width < 148 ? 1 : width < 238 ? 2 : 3
    readonly property var visibleSegments: segments.slice(-trailingCount)
    readonly property var hiddenSegments: segments.slice(0, -trailingCount)
    signal navigate(string path)
    signal editingCancelled

    implicitWidth: 156
    implicitHeight: 30

    function pathSegments(value) {
        if (!value)
            return [];
        const spelling = localPath ? value.replace(/\\/g, "/") : value;
        const names = spelling.split("/").filter(segment => segment.length > 0);
        let root = "/";
        if (localPath && spelling.startsWith("//") && names.length >= 2)
            root = "//" + names.shift() + "/" + names.shift();
        else if (localPath && /^[A-Za-z]:\//.test(spelling))
            root = names.shift() + "/";
        else if (!spelling.startsWith("/"))
            return [
                {
                    label: spelling,
                    path: spelling
                }
            ];
        const result = [
            {
                label: root,
                path: root
            }
        ];
        let prefix = root;
        for (const name of names) {
            prefix = (prefix.endsWith("/") ? prefix : prefix + "/") + name;
            result.push({
                label: name,
                path: prefix
            });
        }
        return result;
    }

    function focusPath() {
        if (!enabled)
            return false;
        editing = true;
        editor.text = path;
        editor.forceActiveFocus(Qt.ShortcutFocusReason);
        editor.selectAll();
        return true;
    }

    onPathChanged: {
        editing = false;
        if (editor)
            editor.text = path;
    }
    onEnabledChanged: {
        if (!enabled)
            editing = false;
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusControl
        color: Theme.controlBackground
        border.color: Theme.border
        visible: !control.editing
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 1
        spacing: 1
        visible: !control.editing

        AppIconButton {
            id: overflowButton

            objectName: control.inputObjectName + "Parents"
            visible: control.hiddenSegments.length > 0
            label: qsTr("Parent folders")
            iconName: "more"
            onClicked: parentsMenu.popup(overflowButton, 0, height)
        }

        Repeater {
            model: control.visibleSegments

            ToolButton {
                id: crumb

                required property var modelData
                required property int index
                objectName: control.inputObjectName + "Segment" + index
                Layout.maximumWidth: Math.max(18, (control.width - editButton.width - (overflowButton.visible ? overflowButton.width : 0) - 8) / Math.max(1, control.visibleSegments.length))
                text: modelData.label
                Accessible.name: modelData.path
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                leftPadding: 6
                rightPadding: 6
                onClicked: control.navigate(modelData.path)

                contentItem: Text {
                    text: crumb.index === 0 ? crumb.text : "› " + crumb.text
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                    verticalAlignment: Text.AlignVCenter
                    color: Theme.text
                    font.family: Theme.uiFont
                    font.pixelSize: Theme.textBody
                }

                background: Rectangle {
                    radius: Theme.radiusSmall
                    color: crumb.down ? Theme.controlPressed : crumb.hovered ? Theme.controlHover : "transparent"
                    border.color: crumb.visualFocus ? Theme.focus : "transparent"
                    border.width: crumb.visualFocus ? 2 : 0
                }
                AppToolTip {
                    text: crumb.modelData.path
                }
            }
        }

        Item {
            Layout.fillWidth: true
        }

        AppIconButton {
            id: editButton

            objectName: control.inputObjectName + "Edit"
            label: qsTr("Edit path")
            iconName: "edit"
            onClicked: control.focusPath()
        }
    }

    AppTextField {
        id: editor

        anchors.fill: parent
        objectName: control.inputObjectName
        visible: control.editing
        compact: true
        text: control.path
        accessibleName: control.inputLabel
        selectByMouse: true
        onAccepted: {
            const value = text;
            control.editing = false;
            text = control.path;
            control.navigate(value);
        }
        onActiveFocusChanged: {
            if (!activeFocus)
                control.editing = false;
        }
        Keys.onEscapePressed: event => {
            control.editing = false;
            text = control.path;
            control.editingCancelled();
            event.accepted = true;
        }
    }

    AppMenu {
        id: parentsMenu

        objectName: control.inputObjectName + "ParentsMenu"
        Instantiator {
            model: control.hiddenSegments
            delegate: AppMenuItem {
                required property var modelData
                text: modelData.path
                onTriggered: control.navigate(modelData.path)
            }
            onObjectAdded: (index, item) => parentsMenu.insertItem(index, item)
            onObjectRemoved: (index, item) => parentsMenu.removeItem(item)
        }
    }
}
