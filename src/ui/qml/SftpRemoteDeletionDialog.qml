pragma ComponentBehavior: Bound

import QtQuick

ConfirmationDialog {
    id: dialog

    required property var session
    required property string directory
    required property bool ready
    property var selection: null
    signal removalRequested(string path, bool folder)

    heading: selection?.folder ? qsTranslate("SftpBrowser", "Delete folder?") : qsTranslate("SftpBrowser", "Delete file?")
    description: selection?.folder ? qsTr("%1 and all its contents will be permanently removed from the remote host.").arg(selection.name) : qsTranslate("SftpBrowser", "%1 will be permanently removed from the remote host.").arg(selection?.name ?? "")
    acceptText: qsTranslate("SftpBrowser", "Delete")
    rejectText: qsTranslate("SftpBrowser", "Cancel")
    destructive: true
    acceptEnabled: ready && !!session && selection?.session === session && selection?.directory === directory

    function present(path, name, folder, sourceItem) {
        if (!ready || !session)
            return;
        selection = {
            path,
            name,
            folder,
            session,
            directory
        };
        openFrom(sourceItem);
    }

    onAccepted: {
        if (acceptEnabled)
            removalRequested(selection.path, selection.folder);
    }
    onClosed: selection = null
}
