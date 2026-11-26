import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpPermissions"
    visible: true
    width: 760
    height: 480
    when: windowShown

    component Endpoint: QtObject {
        property int calls: 0
        property string lastPath: ""
        property int lastMode: 0

        function setEntryMode(path, mode) {
            ++calls;
            lastPath = path;
            lastMode = mode;
            return true;
        }
    }

    Endpoint {
        id: origin
    }
    Endpoint {
        id: next
    }

    SftpPermissionsDialog {
        id: dialog

        target: origin
    }

    function test_onlyAppliesAValidNewModeToItsOriginalEndpoint() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        dialog.present("/fixture/notes", "notes", 2464);
        tryCompare(dialog, "opened", true);
        const modeField = findChild(dialog.contentItem, "sftpPermissionsOctal");
        const apply = findChild(dialog.contentItem, "sftpPermissionsApply");
        compare(modeField.text, "640");
        verify(!apply.enabled);
        modeField.text = "889";
        verify(!apply.enabled);

        dialog.setBit(1, true);
        compare(modeField.text, "641");
        verify(apply.enabled);
        dialog.target = next;
        verify(!apply.enabled);
        dialog.applyMode();
        compare(origin.calls, 0);
        compare(next.calls, 0);
        dialog.close();
        tryCompare(dialog, "visible", false);

        dialog.target = origin;
        dialog.present("/fixture/notes", "notes", 2464);
        tryCompare(dialog, "opened", true);
        modeField.text = "000";
        verify(apply.enabled);
        mouseClick(apply);
        tryCompare(dialog, "visible", false);
        compare(origin.calls, 1);
        compare(origin.lastPath, "/fixture/notes");
        compare(origin.lastMode, 0);
    }
}
