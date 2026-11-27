pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Dialogs

Item {
    id: picker

    required property var session
    required property string directory
    required property bool ready
    required property var enqueue
    property var request: null
    signal started
    signal failed

    function capture(destination) {
        if (!ready || !session || !directory)
            return false;
        request = {
            session,
            directory,
            destination: destination || directory
        };
        started();
        return true;
    }

    function pick(folder, destination) {
        if (!capture(destination))
            return;
        if (folder)
            folders.open();
        else
            files.open();
    }

    function clear() {
        request = null;
    }

    function submit(urls) {
        const current = request;
        clear();
        if (!ready || !current || current.session !== session || current.directory !== directory || urls.length === 0)
            return false;
        if (enqueue(current.session, current.destination, urls))
            return true;
        failed();
        return false;
    }

    FileDialog {
        id: files

        title: qsTranslate("SftpBrowser", "Upload files")
        fileMode: FileDialog.OpenFiles
        onAccepted: picker.submit(Array.from(selectedFiles, url => url.toString()))
        onRejected: picker.clear()
    }

    FolderDialog {
        id: folders

        title: qsTranslate("SftpBrowser", "Upload folder")
        onAccepted: picker.submit([selectedFolder.toString()])
        onRejected: picker.clear()
    }
}
