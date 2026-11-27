import QtQuick
import QtTest
import Ztermy

TestCase {
    name: "SftpTransferFeedback"

    QtObject {
        id: backend

        property int activeTransferCount: 0
        property var transferBatches: []
        property var transferTasks: []
        signal transferConflictRequested(string taskId, var details)
    }

    TransferCenter {
        id: center

        controller: backend
    }

    function test_packedFailureSuggestsRegularDownloadInsteadOfRetry() {
        const packed = {
            status: "failed",
            errorCode: "packed-archive",
            errorMessage: "Generic error"
        };
        compare(center.batchStatusText(packed), "Packed download failed. Try Download instead.");
        verify(!center.batchCanRetry(packed));

        const ordinary = {
            status: "failed",
            errorCode: "remote-io",
            errorMessage: "Generic error"
        };
        compare(center.batchStatusText(ordinary), ordinary.errorMessage);
        verify(center.batchCanRetry(ordinary));
        verify(center.batchCanRetry({
            status: "interrupted"
        }));
    }
}
