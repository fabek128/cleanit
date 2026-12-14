import QtQuick
import QtQuick.Controls

CheckBox {
    id: control
    required property Theme theme
    spacing: 8
    font.family: theme.font
    font.pixelSize: 12
    indicator: Rectangle {
        x: control.leftPadding
        y: (control.height - height) / 2
        implicitWidth: 16
        implicitHeight: 16
        width: implicitWidth
        height: implicitHeight
        color: control.checkState === Qt.Unchecked ? control.theme.raised : control.theme.accent
        border.color: control.visualFocus ? control.theme.accent : control.theme.border
        border.width: control.visualFocus ? 2 : 1
        Text {
            anchors.centerIn: parent
            color: control.theme.accentText
            text: control.checkState === Qt.Checked ? "✓" : control.checkState === Qt.PartiallyChecked ? "−" : ""
            font.pixelSize: 12
        }
    }
    contentItem: Caption {
        theme: control.theme
        text: control.text
        font: control.font
        leftPadding: control.indicator.width + control.spacing
        elide: Text.ElideMiddle
        verticalAlignment: Text.AlignVCenter
    }
}
