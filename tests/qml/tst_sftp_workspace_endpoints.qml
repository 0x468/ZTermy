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
    MockConnection {
        id: terminalA
    }
    MockConnection {
        id: terminalB
    }

    component MockLocalBrowser: QtObject {
        property string path
        property string error: ""
        property bool busy: false
        property var entries: []
    }

    MockLocalBrowser {
        id: leftLocal
        path: "C:/left"
    }
    MockLocalBrowser {
        id: rightLocal
        path: "C:/right"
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
        property var sftpTerminalSources: []
        property string activeTerminalTabId: ""
        property int terminalActivations: 0
        property string credentialOperationError: ""
        property string lastOpened: ""
        property bool lastFromTerminal: false
        property int transfers: 0
        property var lastTransferLocal: null
        property var lastTransferRemote: null
        property var lastTransferPaths: []
        property var lastCopySource: null
        property var lastCopyTarget: null
        property string lastCopyPath: ""
        property var lastBatchPaths: []
        function createSftpLocalPane(owner) {
            return owner.selectorName === "sftpWorkspaceLeftEndpoint" ? leftLocal : rightLocal;
        }

        function openSftpBrowsePane(id, fromTerminal) {
            lastOpened = id;
            lastFromTerminal = fromTerminal;
            if (fromTerminal)
                return id === "session-a" ? terminalA : id === "session-b" ? terminalB : handoff;
            return id === "a" ? hostA : id === "b" ? hostB : null;
        }

        function activateTerminalTab(id) {
            ++terminalActivations;
            activeTerminalTabId = id;
        }

        function enqueueSftpWorkspaceTransfer(connection, local, sources) {
            ++transfers;
            lastTransferRemote = connection;
            lastTransferLocal = local;
            lastTransferPaths = sources;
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
        compare(right.valueAt(right.currentIndex), "@terminal:fixture-terminal");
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

    function test_rightLocalOwnsPathAndTransferDirection() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        choose(right, right.indexOfValue("@local"));
        const leftFiles = findChild(workspace, "sftpWorkspaceLeftLocalFiles");
        const rightFiles = findChild(workspace, "sftpWorkspaceRightLocalFiles");
        verify(leftFiles && rightFiles);
        verify(leftFiles.visible && rightFiles.visible);
        compare(leftFiles.fileBrowser.path, "C:/left");
        compare(rightFiles.fileBrowser.path, "C:/right");
        rightLocal.path = "C:/right/next";
        compare(leftFiles.fileBrowser.path, "C:/left");

        choose(left, left.indexOfValue("a"));
        const remoteFiles = findChild(workspace, "sftpWorkspaceLeftRemoteFiles");
        verify(remoteFiles?.canDownload);
        remoteFiles.downloadRequested();
        compare(backend.lastTransferRemote, hostA);
        compare(backend.lastTransferLocal, rightLocal);
        compare(backend.lastTransferPaths, []);
        rightFiles.uploadRequested("C:/right/next/file.txt");
        compare(backend.lastTransferRemote, hostA);
        compare(backend.lastTransferLocal, rightLocal);
        compare(backend.lastTransferPaths, ["C:/right/next/file.txt"]);

        choose(right, 0);
        verify(!rightFiles.visible);
        choose(right, right.indexOfValue("@local"));
        compare(rightFiles.fileBrowser.path, "C:/right/next");
        choose(left, 0);
        choose(right, 0);
    }

    function test_sshSelectionDoesNotActivateTerminal() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        const a = {
            id: "tab-a",
            sessionId: "session-a",
            title: "A",
            identity: "a.invalid"
        };
        const b = {
            id: "tab-b",
            sessionId: "session-b",
            title: "B",
            identity: "b.invalid"
        };
        backend.activeTerminalTabId = "other-tab";
        backend.sftpTerminalSources = [a, b];
        verify(left.indexOfValue("@terminal:session-a") >= 0);
        choose(left, left.indexOfValue("@terminal:session-a"));
        compare(backend.lastOpened, "session-a");
        compare(backend.lastFromTerminal, true);
        choose(right, right.indexOfValue("@terminal:session-b"));
        compare(backend.lastOpened, "session-b");
        compare(workspace.fileConnection, terminalB);
        compare(terminalA.closeCount, 0);
        compare(backend.activeTerminalTabId, "other-tab");
        compare(backend.terminalActivations, 0);

        backend.sftpTerminalSources = [a];
        compare(right.valueAt(right.currentIndex), "@terminal:session-b");
        compare(workspace.fileConnection, terminalB);
        compare(terminalB.closeCount, 0);
        choose(left, 0);
        compare(terminalA.closeCount, 1);
        compare(terminalB.closeCount, 0);
        choose(right, 0);
        compare(terminalB.closeCount, 1);
        backend.sftpTerminalSources = [];
    }
}
