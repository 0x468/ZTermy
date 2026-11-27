import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpClipboardUpload"
    visible: true
    width: 720
    height: 540
    when: windowShown
    property var requests: []
    property bool queueAvailable: true
    property int backgroundClicks: 0

    QtObject {
        id: original
    }
    QtObject {
        id: replacement
    }
    QtObject {
        id: clipboard

        property int reads: 0
        signal filesReady(var files, string errorCode)
        function requestRead() {
            ++reads;
            return true;
        }
    }
    QtObject {
        id: cut

        property string result: "native"
        property string requestedTarget: ""
        property var destinationOwner: null
        property var capturedPaths: []
        property var copySnapshot: ({})
        signal cutFinished(var owner, string source, string target, bool complete)
        signal crossCutFinished(var owner, string directory, bool complete, var paths)

        function captureCut(owner, session, directory, paths) {
            capturedPaths = paths;
            return true;
        }
        function pasteCut(owner, target, destination, controller) {
            requestedTarget = target;
            destinationOwner = destination;
            return result;
        }
        function captureCopy(owner, source, directory, paths) {
            copySnapshot = { owner, directory, paths };
            return true;
        }
        function copySelection() {
            return copySnapshot;
        }
    }
    MouseArea {
        anchors.fill: parent
        onClicked: ++fixture.backgroundClicks
    }
    SftpClipboardUploadDialog {
        id: dialog

        fileClipboard: clipboard
        internalClipboard: cut
        enqueueUpload: (session, target, urls) => {
            fixture.requests.push({
                session,
                target,
                urls
            });
            return fixture.queueAvailable;
        }
    }
    SignalSpy {
        id: readErrors

        target: dialog
        signalName: "readFailed"
    }
    SignalSpy {
        id: directoryMoves

        target: dialog
        signalName: "directoryMoved"
    }

    function init() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        dialog.session = original;
        dialog.directory = "/test";
        dialog.ready = true;
        fixture.queueAvailable = true;
        fixture.requests = [];
        fixture.backgroundClicks = 0;
        clipboard.reads = 0;
        readErrors.clear();
        directoryMoves.clear();
        cut.result = "native";
        cut.requestedTarget = "";
        cut.capturedPaths = [];
        cut.copySnapshot = ({});
    }

    function snapshot() {
        return [
            {
                label: "one file.txt",
                url: "file:///C:/fixture/one%20file.txt"
            },
            {
                label: "folder",
                url: "file:///C:/fixture/folder"
            }
        ];
    }

    function test_onlyQueuesCapturedFilesAfterConfirmation() {
        const files = snapshot();
        verify(dialog.present(files, original, "/test", "/test/selected", "test@fixture"));
        tryCompare(dialog, "opened", true);
        compare(findChild(dialog, "sftpClipboardDestination").text, "Upload to test@fixture: /test/selected");
        files[0].url = "file:///C:/changed";
        compare(fixture.requests.length, 0);
        const button = findChild(dialog, "sftpClipboardUpload");
        mouseClick(button);
        compare(fixture.requests.length, 1);
        compare(fixture.requests[0].session, original);
        compare(fixture.requests[0].target, "/test/selected");
        compare(fixture.requests[0].urls, snapshot().map(file => file.url));
        dialog.submit();
        compare(fixture.requests.length, 1);
        tryCompare(dialog, "visible", false);
    }

    function test_rejectsStaleTargetBeforeAndAfterConfirmation() {
        dialog.session = replacement;
        verify(!dialog.present(snapshot(), original, "/test", "/test"));
        dialog.session = original;
        verify(dialog.present(snapshot(), original, "/test", "/test"));
        tryCompare(dialog, "opened", true);
        dialog.directory = "/elsewhere";
        verify(!findChild(dialog, "sftpClipboardUpload").enabled);
        dialog.submit();
        compare(fixture.requests.length, 0);
        mouseClick(findChild(dialog, "sftpClipboardCancel"));
        tryCompare(dialog, "visible", false);
    }

    function test_queueRefusalKeepsModalAndCancelDoesNotUpload() {
        verify(dialog.present(snapshot(), original, "/test", "/test"));
        tryCompare(dialog, "opened", true);
        fixture.queueAvailable = false;
        mouseClick(findChild(dialog, "sftpClipboardUpload"));
        verify(dialog.opened && dialog.enqueueFailed);
        compare(fixture.requests.length, 1);
        mouseClick(findChild(dialog, "sftpClipboardCancel"));
        tryCompare(dialog, "visible", false);
        compare(fixture.requests.length, 1);
    }

    function test_modalShieldsBackgroundUntilDismissed() {
        verify(dialog.present(snapshot(), original, "/test", "/test"));
        tryCompare(dialog, "opened", true);
        mouseClick(fixture, 20, 20);
        compare(fixture.backgroundClicks, 0);
        mouseClick(findChild(dialog, "sftpClipboardCancel"));
        if (dialog.visible) {
            mouseClick(fixture, 20, 20);
            compare(fixture.backgroundClicks, 0);
        }
        tryCompare(dialog, "visible", false);
        mouseClick(fixture, 20, 20);
        compare(fixture.backgroundClicks, 1);
    }

    function test_delayedClipboardResultNeverChangesRemoteDestination() {
        verify(dialog.requestUpload("/test/subfolder", "test@fixture"));
        verify(!dialog.requestUpload("/test/other", "test@fixture"));
        compare(clipboard.reads, 1);
        dialog.session = replacement;
        clipboard.filesReady(snapshot(), "");
        verify(!dialog.visible);
        compare(fixture.requests.length, 0);

        dialog.session = original;
        verify(dialog.requestUpload("/test/subfolder", "test@fixture"));
        clipboard.filesReady(snapshot(), "");
        tryCompare(dialog, "opened", true);
        compare(dialog.targetDirectory, "/test/subfolder");
        mouseClick(findChild(dialog, "sftpClipboardCancel"));
        tryCompare(dialog, "visible", false);
    }

    function test_noFilesAndClipboardFailureAreNotUploads() {
        verify(dialog.requestUpload("/test", "test@fixture"));
        clipboard.filesReady([], "");
        compare(readErrors.signalArguments[0][0], "empty");
        verify(dialog.requestUpload("/test", "test@fixture"));
        clipboard.filesReady([], "unavailable");
        compare(readErrors.signalArguments[1][0], "unavailable");
        verify(!dialog.visible);
        compare(fixture.requests.length, 0);
    }

    function test_cutConsumesPasteWithoutNativeUpload() {
        dialog.captureCut(["/test/a.txt"]);
        compare(cut.capturedPaths, ["/test/a.txt"]);
        cut.result = "";
        verify(dialog.requestPaste("/test/target", ""));
        compare(cut.requestedTarget, "/test/target");
        compare(cut.destinationOwner, original);
        compare(clipboard.reads, 0);
        cut.result = "cut-endpoint";
        verify(!dialog.requestPaste("/test/target", ""));
        compare(clipboard.reads, 0);
        compare(readErrors.signalArguments[readErrors.count - 1][0], "cut-endpoint");
    }

    function test_refreshOnlyAffectsMovedDirectoriesOnOriginalConnection() {
        cut.cutFinished(replacement, "/test", "/new", true);
        cut.cutFinished(original, "/other", "/new", true);
        compare(directoryMoves.count, 0);
        cut.cutFinished(original, "/test", "/new", false);
        compare(directoryMoves.count, 1);
        compare(readErrors.signalArguments[0][0], "cut-incomplete");
        dialog.directory = "/new";
        cut.cutFinished(original, "/test", "/new", true);
        compare(directoryMoves.count, 2);
    }

    function test_crossCutReportsRecoverablePathsWithoutNavigating() {
        const paths = ["/test/.ztermy-move-123"];
        cut.crossCutFinished(replacement, "/test", false, paths);
        compare(readErrors.count, 0);
        cut.crossCutFinished(original, "/another-directory", false, paths);
        compare(directoryMoves.count, 0);
        compare(readErrors.signalArguments[0][0], "cut-recovery");
        verify(dialog.messageForError("cut-recovery").includes(paths[0]));
        cut.crossCutFinished(original, "/test", true, []);
        compare(directoryMoves.count, 1);
    }

    function test_copyPreservesCapturedOwnerAndDirectories() {
        dialog.captureCopy(["/test/file.txt"]);
        dialog.session = replacement;
        dialog.directory = "/receiving";
        cut.result = "copy";
        const calls = [];
        dialog.enqueueCopy = (owner, from, target, paths) => {
            calls.push({ owner, from, target, paths });
            return true;
        };
        try {
            verify(dialog.requestPaste("/receiving", ""));
            compare(calls.length, 1);
            compare(calls[0].owner, original);
            compare(calls[0].from, "/test");
            compare(calls[0].target, "/receiving");
            compare(calls[0].paths, ["/test/file.txt"]);
            compare(clipboard.reads, 0);
        } finally {
            dialog.enqueueCopy = null;
        }
    }
}
