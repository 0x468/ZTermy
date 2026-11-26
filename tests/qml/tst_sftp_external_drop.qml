import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpExternalDrop"

    property string directoryUnderPointer: "/source/one"
    property bool queueSucceeds: true
    property var queued: null

    SftpUploadDropArea {
        id: area

        resolveDirectory: point => point.x >= 20 ? fixture.directoryUnderPointer : ""
        enqueueUpload: (files, directory) => {
            if (!fixture.queueSucceeds)
                return false;
            fixture.queued = {
                files,
                directory
            };
            return true;
        }
    }

    function eventWith(urls, actions) {
        return {
            hasUrls: urls.length > 0,
            urls,
            supportedActions: actions,
            x: 20,
            y: 30,
            accepted: false,
            action: Qt.IgnoreAction,
            accept(action){
                this.accepted = true;
                this.action = action;
            }
        };
    }

    function init() {
        directoryUnderPointer = "/source/one";
        queueSucceeds = true;
        queued = null;
        area.hoveredDirectory = "";
    }

    function test_usesTheLiveDropDirectoryAndExplicitCopy() {
        const urls = ["file:///C:/test%20space", "file:///C:/upload.txt"];
        const drop = eventWith(urls, Qt.CopyAction | Qt.MoveAction);
        area.updateHover(drop);
        compare(area.hoveredDirectory, "/source/one");

        directoryUnderPointer = "/source/two";
        area.finishDrop(drop);
        compare(drop.action, Qt.CopyAction);
        compare(area.hoveredDirectory, "");
        compare(queued.files, urls);
        compare(queued.directory, "/source/two");
    }

    function test_rejectsUnavailableTargetsOrUnsupportedPayloads() {
        const file = "file:///C:/upload.txt";
        const badEvents = [eventWith([file], Qt.MoveAction), eventWith(["https://example.invalid/file", file], Qt.CopyAction), eventWith([], Qt.CopyAction)];
        for (const drop of badEvents) {
            area.updateHover(drop);
            compare(area.hoveredDirectory, "");
            area.finishDrop(drop);
            verify(!drop.accepted);
        }

        const outside = eventWith([file], Qt.CopyAction);
        outside.x = 10;
        area.finishDrop(outside);
        verify(!outside.accepted);
        isNull();
    }

    function test_preservesRejectionWhenTheQueueDoesNotAccept() {
        const drop = eventWith(["file:///C:/upload.txt"], Qt.CopyAction);
        area.updateHover(drop);
        verify(drop.accepted);
        queueSucceeds = false;
        area.finishDrop(drop);
        verify(!drop.accepted);
        compare(area.hoveredDirectory, "");
        isNull();
    }

    function isNull() {
        compare(queued, null);
    }
}
