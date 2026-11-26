import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpArchiveDialog"
    visible: true
    width: 840
    height: 600
    when: windowShown

    QtObject {
        id: owner

        property var lastPaths: []
        property string lastName: ""
        property int cancelled: 0
        property int requests: 0
        signal runningChanged(bool running)
        signal tarArchiveFinished(double id, string reason)
        function beginTarArchive(paths, name) {
            lastPaths = paths;
            lastName = name;
            ++requests;
            return 17;
        }
        function cancelTarArchive(requestId) {
            cancelled = requestId;
        }
    }
    QtObject {
        id: replacement
    }
    SftpArchiveDialog {
        id: dialog

        session: owner
        directory: "/fixture"
    }
    SignalSpy {
        id: refreshed

        target: dialog
        signalName: "archiveCreated"
    }

    function init() {
        dialog.session = owner;
        dialog.directory = "/fixture";
        owner.requests = 0;
        owner.cancelled = 0;
        refreshed.clear();
    }

    function test_cancelUsesOriginalRequestAndRetainsTheName() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        verify(!dialog.canArchive(["/fixture/a", "/another/b"]));
        const paths = ["/fixture/a", "/fixture/b"];
        dialog.present(paths, "a");
        tryCompare(dialog, "opened", true);
        paths[0] = "/another/a";
        const field = findChild(dialog.contentItem, "sftpTarNameField");
        const create = findChild(dialog.contentItem, "sftpTarCreate");
        const cancel = findChild(dialog.contentItem, "sftpTarCancel");
        verify(field && create && cancel);
        field.text = "review.tar";
        mouseClick(create);
        compare(owner.lastPaths, ["/fixture/a", "/fixture/b"]);
        compare(owner.lastName, "review.tar");
        verify(!create.enabled);
        owner.tarArchiveFinished(99, "");
        verify(dialog.busy);
        mouseClick(cancel);
        compare(owner.cancelled, 17);
        verify(!cancel.enabled);
        owner.tarArchiveFinished(17, "cancelled");
        verify(!dialog.busy && create.enabled);
        compare(field.text, "review.tar");
        compare(refreshed.count, 0);
        mouseClick(cancel);
        tryCompare(dialog, "visible", false);
    }

    function test_neverRetargetsAndRefreshesOnlyTheOriginalView() {
        dialog.present(["/fixture/a"], "a");
        tryCompare(dialog, "opened", true);
        dialog.session = replacement;
        dialog.submit();
        compare(owner.requests, 0);
        dialog.session = owner;
        dialog.submit();
        compare(owner.requests, 1);
        dialog.directory = "/another";
        owner.tarArchiveFinished(17, "");
        tryCompare(dialog, "visible", false);
        compare(refreshed.count, 0);

        dialog.directory = "/fixture";
        dialog.present(["/fixture/b"], "b");
        tryCompare(dialog, "opened", true);
        dialog.submit();
        owner.tarArchiveFinished(17, "");
        tryCompare(dialog, "visible", false);
        compare(refreshed.count, 1);
    }
}
