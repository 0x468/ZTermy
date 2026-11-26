pragma ComponentBehavior: Bound

import QtQuick

DropArea {
    id: area

    required property var resolveDirectory
    required property var enqueueUpload
    property string hoveredDirectory: ""

    keys: ["text/uri-list"]

    function resolveDrop(event) {
        if (!event.hasUrls || !(event.supportedActions & Qt.CopyAction))
            return null;
        const files = Array.from(event.urls, url => String(url));
        if (files.length === 0 || files.some(url => !url.startsWith("file:")))
            return null;
        const directory = resolveDirectory(Qt.point(event.x, event.y));
        return directory ? {
            files,
            directory
        } : null;
    }

    function updateHover(event) {
        hoveredDirectory = resolveDrop(event)?.directory ?? "";
        event.accepted = hoveredDirectory !== "";
    }

    function finishDrop(event) {
        const target = resolveDrop(event);
        const submit = enqueueUpload;
        hoveredDirectory = "";
        if (target && submit(target.files, target.directory))
            event.accept(Qt.CopyAction);
        else
            event.accepted = false;
    }

    onEntered: drag => updateHover(drag)
    onPositionChanged: drag => updateHover(drag)
    onExited: hoveredDirectory = ""
    onDropped: drop => finishDrop(drop)
    onVisibleChanged: {
        if (!visible)
            hoveredDirectory = "";
    }
}
