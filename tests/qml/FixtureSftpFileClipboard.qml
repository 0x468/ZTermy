import QtQuick

QtObject {
    property int reads: 0
    signal filesReady(var files, string errorCode)

    function requestRead() {
        ++reads;
        return true;
    }
}
