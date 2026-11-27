pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Dialogs

Item {
    id: pickers

    required property var fileBrowser
    property alias downloadFile: downloadDialog
    property alias downloadBatch: downloadBatchDialog

    function pickUpload(folder, destination) {
        nativeUpload.pick(folder, destination);
    }

    function clearDownload() {
        fileBrowser.pendingDownloadPath = "";
        fileBrowser.pendingDownloadSize = 0;
        fileBrowser.pendingDownloadModified = -1;
        fileBrowser.pendingDownloadOrigin = null;
    }

    SftpLocalUploadPicker {
        id: nativeUpload

        objectName: "sftpSidebarNativeUpload"
        session: pickers.fileBrowser.controller.activeSftpPreviewSession
        directory: pickers.fileBrowser.directoryPath
        ready: pickers.fileBrowser.visible && pickers.fileBrowser.controller.activeSftpState === "ready"
        enqueue: (owner, target, urls) => pickers.fileBrowser.controller.enqueueSftpExternalFiles(owner, target, urls)
        onStarted: pickers.fileBrowser.transferQueueRejected = false
        onFailed: pickers.fileBrowser.transferQueueRejected = true
    }

    FileDialog {
        id: downloadDialog

        title: qsTranslate("SftpBrowser", "Save remote file")
        fileMode: FileDialog.SaveFile
        onAccepted: {
            const browser = pickers.fileBrowser;
            if (browser.isCurrentDownloadOrigin(browser.pendingDownloadOrigin))
                browser.controller.enqueueSftpDownload(browser.pendingDownloadPath, selectedFile.toString(), browser.pendingDownloadSize, browser.pendingDownloadModified);
            pickers.clearDownload();
        }
        onRejected: pickers.clearDownload()
    }

    FolderDialog {
        id: downloadBatchDialog

        objectName: "sftpSidebarDownloadFolder"
        title: qsTranslate("SftpBrowser", "Choose download folder")
        onAccepted: pickers.fileBrowser.submitBatchDownload(selectedFolder.toString())
        onRejected: {
            pickers.fileBrowser.pendingDownloadPaths = [];
            pickers.fileBrowser.pendingPackedDownload = false;
            pickers.fileBrowser.pendingDownloadOrigin = null;
        }
    }
}
