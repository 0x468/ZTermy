import QtQuick

// The app registers the native observer at startup. Endpoint tests do not drag the divider.
Item {
    signal pointerPressed(point position)
    signal pointerMoved(point position)
    signal resetRequested
}
