pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls

AppMenu {
    id: menu

    required property var browser
    required property bool canPaste
    signal treeViewRequested

    objectName: "sftpWorkspaceRemoteViewMenu"

    AppMenuItem {
        objectName: "sftpWorkspaceToggleTreeView"
        text: menu.browser.treeView ? qsTranslate("SftpBrowser", "List view") : qsTranslate("SftpBrowser", "Tree view")
        enabled: menu.browser.canNavigate && menu.browser.directoryModel?.viewMode !== undefined
        onTriggered: menu.treeViewRequested()
    }

    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Upload files")
        enabled: menu.browser.canPickLocalUpload
        onTriggered: menu.browser.pickLocalUpload(false, "")
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Upload folder")
        enabled: menu.browser.canPickLocalUpload
        onTriggered: menu.browser.pickLocalUpload(true, "")
    }
    AppMenuItem {
        objectName: "sftpWorkspacePasteFiles"
        text: qsTranslate("SftpClipboardUploadDialog", "Paste files")
        enabled: menu.canPaste
        onTriggered: menu.browser.requestClipboardUpload()
    }
    AppMenuSeparator {}

    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Show hidden files")
        checkable: true
        checked: menu.browser.directoryModel?.showHidden ?? false
        onToggled: menu.browser.directoryModel.showHidden = checked
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Copy path")
        enabled: menu.browser.status === "Ready" && menu.browser.connection.path.length > 0
        onTriggered: menu.browser.copyPathTextRequested([menu.browser.connection.path])
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Directories first")
        checkable: true
        checked: menu.browser.directoryModel?.directoriesFirst ?? false
        onToggled: menu.browser.directoryModel.directoriesFirst = checked
    }
    AppMenuItem {
        text: qsTranslate("SftpWorkspaceRemotePane", "Compact list")
        checkable: true
        checked: menu.browser.compactRows
        onToggled: menu.browser.compactRows = checked
    }
    ButtonGroup {
        id: encodingGroup
    }
    AppMenuItem {
        objectName: "sftpWorkspaceEncodingUtf8"
        text: qsTranslate("SftpBrowser", "Filename encoding: UTF-8")
        visible: menu.browser.connection?.filenameEncoding !== undefined
        enabled: menu.browser.canNavigate && !menu.browser.connection.mutationPending
        checkable: true
        checked: menu.browser.connection?.filenameEncoding === "utf-8"
        ButtonGroup.group: encodingGroup
        onTriggered: {
            if (menu.browser.connection.filenameEncoding !== "utf-8")
                menu.browser.filenameEncodingRequested("utf-8");
        }
    }
    AppMenuItem {
        objectName: "sftpWorkspaceEncodingGb18030"
        text: qsTranslate("SftpBrowser", "Filename encoding: GB18030")
        visible: menu.browser.connection?.filenameEncoding !== undefined
        enabled: menu.browser.canNavigate && !menu.browser.connection.mutationPending
        checkable: true
        checked: menu.browser.connection?.filenameEncoding === "gb18030"
        ButtonGroup.group: encodingGroup
        onTriggered: {
            if (menu.browser.connection.filenameEncoding !== "gb18030")
                menu.browser.filenameEncodingRequested("gb18030");
        }
    }
    AppMenuSeparator {}
    ButtonGroup {
        id: sortGroup
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Name")
        checkable: true
        checked: menu.browser.directoryModel?.sortColumn === "name"
        ButtonGroup.group: sortGroup
        onTriggered: menu.browser.directoryModel.sortColumn = "name"
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Modified")
        checkable: true
        checked: menu.browser.directoryModel?.sortColumn === "modified"
        ButtonGroup.group: sortGroup
        onTriggered: menu.browser.directoryModel.sortColumn = "modified"
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Size")
        checkable: true
        checked: menu.browser.directoryModel?.sortColumn === "size"
        ButtonGroup.group: sortGroup
        onTriggered: menu.browser.directoryModel.sortColumn = "size"
    }
    AppMenuItem {
        text: qsTranslate("SftpBrowser", "Type")
        checkable: true
        checked: menu.browser.directoryModel?.sortColumn === "type"
        ButtonGroup.group: sortGroup
        onTriggered: menu.browser.directoryModel.sortColumn = "type"
    }
    AppMenuItem {
        text: qsTranslate("SftpWorkspaceRemotePane", "Descending")
        checkable: true
        checked: menu.browser.directoryModel ? !menu.browser.directoryModel.sortAscending : false
        onToggled: menu.browser.directoryModel.sortAscending = !checked
    }
}
