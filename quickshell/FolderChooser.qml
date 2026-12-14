import QtQuick
import QtQuick.Dialogs

FolderDialog {
    required property var chosen

    Component.onCompleted: open()
    onAccepted: chosen(decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, "")))
}
