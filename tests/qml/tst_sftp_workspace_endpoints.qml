import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpWorkspaceEndpoints"
    visible: true
    width: 880
    height: 540
    when: windowShown

    component MockConnection: QtObject {
        property var directoryModel: null
        property var previewSession: null
        property string status: "Connecting"
        property string path: ""
        property bool mutationFailed: false
        property int closeCount: 0
        signal changed
        signal hostKeyConfirmationRequired(string endpoint, string algorithm, string fingerprint)
        signal hostKeyChanged(string endpoint, string algorithm, string fingerprint)

        function close() {
            ++closeCount;
        }
    }

    MockConnection {
        id: hostA
    }
    MockConnection {
        id: hostB
    }
    MockConnection {
        id: handoff
    }

    QtObject {
        id: backend

        property var hostProfiles: [
            {
                id: "a",
                name: "Fixture A",
                host: "a.invalid"
            },
            {
                id: "b",
                name: "Fixture B",
                host: "b.invalid"
            },
            {
                id: "fail",
                name: "Unavailable",
                host: "unavailable.invalid"
            }
        ]
        property var terminalTabs: []
        property string activeTerminalTabId: ""
        property string credentialOperationError: ""
        property string lastOpened: ""
        property bool lastFromTerminal: false
        property int transfers: 0
        property var lastCopySource: null
        property var lastCopyTarget: null
        property string lastCopyPath: ""
        property var lastBatchPaths: []
        property QtObject localFiles: QtObject {
            property string path: "C:/fixture"
            property string error: ""
            property bool busy: false
            property var entries: []
        }

        function openSftpBrowsePane(id, fromTerminal) {
            lastOpened = id;
            lastFromTerminal = fromTerminal;
            return id === "a" ? hostA : id === "b" ? hostB : fromTerminal ? handoff : null;
        }

        function enqueueSftpWorkspaceTransfer(connection, sources, target) {
            ++transfers;
            return true;
        }
        function enqueueSftpWorkspaceRemoteCopy(source, target, path) {
            lastCopySource = source;
            lastCopyTarget = target;
            lastCopyPath = path;
            return true;
        }
        function enqueueSftpWorkspaceRemoteBatch(source, target, paths) {
            lastCopySource = source;
            lastCopyTarget = target;
            lastBatchPaths = paths;
            return true;
        }
    }

    SftpWorkspacePane {
        id: workspace

        anchors.fill: parent
        controller: backend
    }

    function choose(picker, index) {
        picker.currentIndex = index;
        picker.activated(index);
    }

    function test_connectionOwnership() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        const local = findChild(workspace, "localFileList");
        verify(left && right && local);
        compare(local.visible, true);

        choose(right, 2);
        compare(backend.lastOpened, "b");
        compare(workspace.fileConnection, hostB);
        compare(right.currentIndex, 2);
        choose(left, 1);
        compare(backend.lastOpened, "a");
        compare(local.visible, false);
        compare(workspace.fileConnection, hostB);
        compare(hostB.closeCount, 0);
        workspace.queueRemoteCopy(hostA, hostB, "/from/fixture.txt");
        compare(backend.lastCopySource, hostA);
        compare(backend.lastCopyTarget, hostB);
        compare(backend.lastCopyPath, "/from/fixture.txt");
        workspace.queueRemoteBatch(hostB, hostA, ["/from/fixture.txt", "/from/folder"]);
        compare(backend.lastCopySource, hostB);
        compare(backend.lastCopyTarget, hostA);
        compare(backend.lastBatchPaths, ["/from/fixture.txt", "/from/folder"]);

        choose(left, 3);
        compare(backend.lastOpened, "fail");
        compare(left.currentIndex, 1);
        compare(hostA.closeCount, 0);
        compare(hostB.closeCount, 0);

        workspace.openFromTerminal("fixture-terminal", "Test terminal");
        compare(workspace.fileConnection, handoff);
        compare(backend.lastFromTerminal, true);
        compare(right.valueAt(right.currentIndex), "@handoff");
        compare(hostB.closeCount, 1);
        compare(hostA.closeCount, 0);
        choose(left, 0);
        compare(local.visible, true);
        compare(hostA.closeCount, 1);
        compare(handoff.closeCount, 0);
        choose(right, 0);
        compare(workspace.fileConnection, null);
        compare(handoff.closeCount, 1);
        compare(backend.transfers, 0);
    }
}
