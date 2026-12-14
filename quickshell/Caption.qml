import QtQuick
import QtQuick.Controls

Label {
    required property Theme theme
    property bool muted: false
    color: muted ? theme.muted : theme.text
    font.family: theme.font
    font.pixelSize: 13
    textFormat: Text.PlainText
}
