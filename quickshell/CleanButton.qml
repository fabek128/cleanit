import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Button {
    id: button
    required property Theme theme
    property bool primary: false
    property bool destructive: false
    property string iconPath: ""
    property bool alignLeft: false
    flat: false
    hoverEnabled: true
    leftPadding: 12
    rightPadding: 12
    topPadding: 6
    bottomPadding: 6
    implicitHeight: Math.max(32, implicitContentHeight + topPadding + bottomPadding)
    font.family: theme.font
    font.pixelSize: 12
    font.bold: primary
    background: Rectangle {
        color: !button.enabled ? button.theme.surface : button.destructive && button.primary
            ? button.theme.danger : button.primary ? button.theme.accent
            : button.hovered || button.down ? button.theme.selected : button.theme.raised
        border.color: button.visualFocus ? button.theme.accent : button.destructive
            ? button.theme.danger : button.theme.border
        border.width: button.visualFocus ? 2 : 1
    }
    contentItem: RowLayout {
        spacing: 8
        Glyph {
            visible: button.iconPath.length > 0
            implicitWidth: 15
            implicitHeight: 15
            path: button.iconPath
            color: button.theme.secondary
        }
        Text {
            Layout.fillWidth: true
            Layout.fillHeight: true
            text: button.text
            font: button.font
            color: !button.enabled ? button.theme.muted : button.primary
                ? button.theme.accentText : button.destructive ? button.theme.danger : button.theme.text
            horizontalAlignment: button.alignLeft ? Text.AlignLeft : Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
            textFormat: Text.PlainText
        }
    }
}
