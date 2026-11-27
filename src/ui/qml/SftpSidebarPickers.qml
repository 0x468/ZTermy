pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Dialogs

Item {
    id: pickers

    required property var fileBrowser
    property alias uploadFiles: uploadDialog
    property alias uploadFolder: uploadFolderDialog
    property alias downloadFile: downloadDialog
    property alias downloadBatch: downloadBatchDialog

    function clearDownload() {
        fileBrowser.pendingDownloadPath = "";
        fileBrowser.pendingDownloadSize = 0;
        fileBrowser.pendingDownloadModified = -1;
        fileBrowser.pendingDownloadOrigin = null;
    }

    FileDialog {
        id: uploadDialog

        title: qsTranslate("SftpBrowser", "Upload files")
        fileMode: FileDialog.OpenFiles
        onAccepted: pickers.fileBrowser.controller.enqueueSftpUploadBatch(Array.from(selectedFiles, file => file.toString()))
    }

    FolderDialog {
        id: uploadFolderDialog

        title: qsTranslate("SftpBrowser", "Upload folder")
        onAccepted: pickers.fileBrowser.controller.enqueueSftpUploadBatch([selectedFolder.toString()])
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
