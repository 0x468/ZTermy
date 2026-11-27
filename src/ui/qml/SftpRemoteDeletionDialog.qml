pragma ComponentBehavior: Bound

import QtQuick

ConfirmationDialog {
    id: dialog

    required property var session
    required property string directory
    required property bool ready
    property var selection: null
    signal removalRequested(var paths, bool folder)

    heading: selection?.paths.length > 1 ? qsTr("Delete %1 items?").arg(selection.paths.length) : selection?.folder ? qsTranslate("SftpBrowser", "Delete folder?") : qsTranslate("SftpBrowser", "Delete file?")
    description: selection?.paths.length > 1 ? qsTr("The selected items, including any folders and their contents, will be permanently removed from the remote host.") : selection?.folder ? qsTr("%1 and all its contents will be permanently removed from the remote host.").arg(selection.name) : qsTranslate("SftpBrowser", "%1 will be permanently removed from the remote host.").arg(selection?.name ?? "")
    acceptText: qsTranslate("SftpBrowser", "Delete")
    rejectText: qsTranslate("SftpBrowser", "Cancel")
    destructive: true
    acceptEnabled: ready && !!session && selection?.session === session && selection?.directory === directory

    function present(paths, name, folder, sourceItem) {
        if (!ready || !session || !paths.length)
            return;
        selection = {
            paths: Array.from(paths),
            name,
            folder,
            session,
            directory
        };
        openFrom(sourceItem);
    }

    onAccepted: {
        if (acceptEnabled)
            removalRequested(selection.paths, selection.folder);
    }
    onClosed: selection = null
}
