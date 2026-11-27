pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: actions

    required property var fileBrowser
    readonly property var session: fileBrowser.controller.activeSftpPreviewSession
    readonly property bool available: fileBrowser.visible && fileBrowser.controller.activeSftpState === "ready"
    property bool moveRejected: false
    property bool insertRejected: false
    signal uploadRequested(bool folder, string destination)

    onAvailableChanged: {
        if (!available) {
            moveRejected = false;
            insertRejected = false;
            movePopup.close();
        }
    }
    onSessionChanged: {
        moveRejected = false;
        insertRejected = false;
        movePopup.close();
    }

    function present(entry, paths, origin) {
        insertRejected = false;
        menu.filePath = entry.remotePath;
        menu.fileName = entry.name;
        menu.fileIsDirectory = entry.entryType === "directory";
        menu.regularFile = entry.entryType === "file";
        menu.fileSize = entry.size;
        menu.fileModified = entry.modifiedUtcSeconds;
        menu.fileMode = entry.permissions ?? 0;
        menu.downloadPaths = paths;
        menu.origin = origin;
        menu.sourceDirectory = actions.fileBrowser.directoryPath;
        menu.popup();
    }

    function closePreview() {
        previewDialog.close();
    }

    AppMenu {
        id: menu

        objectName: "sftpSidebarEntryMenu"
        property string filePath: ""
        property string fileName: ""
        property bool fileIsDirectory: false
        property bool regularFile: false
        property var fileSize: 0
        property var fileModified: -1
        property int fileMode: 0
        property var downloadPaths: []
        property var origin: null
        property string sourceDirectory: ""
        readonly property bool sourceAvailable: actions.available && actions.fileBrowser.isCurrentDownloadOrigin(origin)
        readonly property bool canUploadHere: sourceAvailable && !!origin?.session && sourceDirectory === actions.fileBrowser.directoryPath

        AppMenuItem {
            objectName: "sftpSidebarUploadFilesHere"
            text: qsTranslate("SftpBrowser", "Upload files")
            visible: menu.fileIsDirectory
            enabled: menu.canUploadHere
            onTriggered: actions.uploadRequested(false, menu.filePath)
        }

        AppMenuItem {
            objectName: "sftpSidebarUploadFolderHere"
            text: qsTranslate("SftpBrowser", "Upload folder")
            visible: menu.fileIsDirectory
            enabled: menu.canUploadHere
            onTriggered: actions.uploadRequested(true, menu.filePath)
        }

        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Copy")
            enabled: menu.sourceAvailable
            onTriggered: actions.fileBrowser.copyFileEntries(menu.downloadPaths)
        }

        AppMenuItem {
            text: qsTranslate("SftpClipboardUploadDialog", "Cut")
            enabled: menu.sourceAvailable
            onTriggered: actions.fileBrowser.cutFileEntries(menu.downloadPaths)
        }

        AppMenuItem {
            objectName: "sftpSidebarCopyPaths"
            text: menu.downloadPaths.length > 1 ? qsTr("Copy paths") : qsTranslate("SftpBrowser", "Copy path")
            enabled: menu.sourceAvailable && menu.sourceDirectory === actions.fileBrowser.directoryPath && menu.downloadPaths.length > 0
            onTriggered: actions.fileBrowser.controller.copySftpPaths(menu.downloadPaths, false)
        }

        AppMenuItem {
            objectName: "sftpSidebarInsertPath"
            text: qsTr("Insert path into terminal")
            enabled: menu.sourceAvailable && !!menu.origin?.session && menu.sourceDirectory === actions.fileBrowser.directoryPath
            onTriggered: actions.insertRejected = !actions.fileBrowser.controller.insertSftpPath(menu.origin.session, menu.sourceDirectory, menu.filePath)
        }

        AppMenuItem {
            text: qsTranslate("SftpBrowser", "Download")
            enabled: menu.sourceAvailable
            onTriggered: {
                if (menu.downloadPaths.length > 1 || menu.fileIsDirectory)
                    actions.fileBrowser.beginBatchDownload(menu.downloadPaths);
                else
                    actions.fileBrowser.beginDownload(menu.filePath, menu.fileSize, menu.fileModified);
            }
        }
        AppMenuItem {
            objectName: "sftpSidebarPackedDownload"
            text: qsTr("Packed download")
            visible: menu.fileIsDirectory || menu.downloadPaths.length > 1
            enabled: menu.sourceAvailable
            onTriggered: actions.fileBrowser.beginBatchDownload(menu.downloadPaths, true)
        }

        AppMenuItem {
            text: qsTranslate("SftpTextPreviewDialog", "Preview text")
            visible: !menu.fileIsDirectory
            enabled: menu.sourceAvailable && menu.origin.session === previewDialog.session
            onTriggered: previewDialog.present(menu.filePath, menu.fileName)
        }

        AppMenuItem {
            text: qsTranslate("SftpTextEditDialog", "Edit remote text")
            visible: !menu.fileIsDirectory
            enabled: menu.sourceAvailable && menu.origin.session === editorDialog.session
            onTriggered: editorDialog.present(menu.filePath, menu.fileName)
        }

        AppMenuItem {
            objectName: "sftpSidebarExternalOpen"
            text: qsTr("Open in default app")
            visible: menu.regularFile
            enabled: menu.sourceAvailable && menu.origin?.session === externalDialog.session
            onTriggered: externalDialog.present(menu.filePath, menu.fileName, false)
        }

        AppMenuItem {
            objectName: "sftpSidebarExternalChoose"
            text: qsTr("Open with…")
            visible: menu.regularFile
            enabled: menu.sourceAvailable && menu.origin?.session === externalDialog.session
            onTriggered: externalDialog.present(menu.filePath, menu.fileName, true)
        }

        AppMenuItem {
            text: qsTranslate("SftpPermissionsDialog", "Permissions")
            enabled: menu.sourceAvailable && !!actions.session
            onTriggered: permissionsDialog.present(menu.filePath, menu.fileName, menu.fileMode)
        }

        AppMenuItem {
            objectName: "sftpSidebarMoveToFolder"
            text: qsTr("Move to folder…")
            enabled: menu.sourceAvailable && !!actions.session && menu.sourceDirectory === actions.fileBrowser.directoryPath
            onTriggered: {
                movePopup.source = actions.session;
                movePopup.sourceDirectory = menu.sourceDirectory;
                movePopup.paths = menu.downloadPaths.slice();
                movePopup.present("move", text, movePopup.sourceDirectory, actions.fileBrowser.directoryModel?.visibleDirectoryPaths?.());
            }
        }
        AppMenuItem {
            objectName: "sftpSidebarMoveToParent"
            text: qsTr("Move to parent folder")
            visible: menu.filePath.lastIndexOf("/") > 0
            enabled: menu.sourceAvailable && !!actions.session
            onTriggered: actions.moveRejected = !actions.session.moveEntriesToParent(menu.downloadPaths, menu.filePath)
        }
        AppMenuItem {
            objectName: "sftpSidebarDuplicateEntry"
            text: qsTr("Create a copy")
            enabled: menu.sourceAvailable && !!actions.session
            onTriggered: {
                actions.moveRejected = false;
                actions.fileBrowser.transferQueueRejected = !actions.fileBrowser.controller.enqueueSftpDuplicate(actions.session, menu.downloadPaths);
            }
        }
        AppMenuItem {
            objectName: "sftpSidebarCreateArchive"
            text: qsTranslate("SftpArchiveDialog", "Create archive")
            visible: menu.regularFile || menu.fileIsDirectory
            enabled: menu.sourceAvailable && archiveDialog.canArchive(menu.downloadPaths)
            onTriggered: archiveDialog.present(menu.downloadPaths, menu.fileName)
        }
        AppMenuItem {
            objectName: "sftpSidebarExtractArchive"
            text: qsTranslate("SftpArchiveDialog", "Extract archive")
            visible: menu.regularFile && menu.downloadPaths.length === 1 && archiveDialog.isExtractableName(menu.fileName)
            enabled: menu.sourceAvailable && !!actions.session
            onTriggered: archiveDialog.presentExtraction(menu.filePath, menu.fileName)
        }
        AppMenuItem {
            objectName: "sftpSidebarDeleteSelection"
            text: qsTranslate("SftpBrowser", "Delete")
            enabled: menu.sourceAvailable && menu.sourceDirectory === actions.fileBrowser.directoryPath
            onTriggered: actions.fileBrowser.requestDelete(menu.filePath, menu.fileName, menu.fileIsDirectory, null, menu.downloadPaths)
        }
    }

    SftpEntryNamePopup {
        id: movePopup

        objectName: "sftpSidebarMoveToFolderPopup"
        property var source: null
        property string sourceDirectory: ""
        property var paths: []
        inputPlaceholder: qsTr("Absolute remote folder path")
        acceptLabel: qsTr("Move")
        onNameSubmitted: destination => {
            if (!actions.available || source !== actions.session || sourceDirectory !== actions.fileBrowser.directoryPath) {
                close();
                return;
            }
            if (source.beginMoveEntries(paths, sourceDirectory, destination)) {
                actions.moveRejected = false;
                close();
            } else {
                errorMessage = qsTr("The move could not be queued. Check the destination folder.");
            }
        }
    }

    SftpTextPreviewDialog {
        id: previewDialog

        session: actions.session
    }

    SftpTextEditDialog {
        id: editorDialog

        session: actions.session
    }

    SftpExternalEditDialog {
        id: externalDialog

        session: actions.session
    }

    SftpArchiveDialog {
        id: archiveDialog

        session: actions.session
        directory: actions.fileBrowser.directoryPath
        onArchiveCreated: actions.fileBrowser.controller.refreshSftpDirectory()
    }

    SftpPermissionsDialog {
        id: permissionsDialog

        target: actions.session
        available: actions.available
    }
}
