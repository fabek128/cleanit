import QtQuick
import QtQuick.Shapes

Shape {
    id: glyph
    required property string path
    required property color color
    property real stroke: 1.8
    width: 16
    height: 16
    implicitWidth: 16
    implicitHeight: 16
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
        fillColor: "transparent"
        strokeColor: glyph.color
        strokeWidth: glyph.stroke
        capStyle: ShapePath.FlatCap
        joinStyle: ShapePath.MiterJoin
        scale: Qt.size(glyph.width / 24, glyph.height / 24)
        PathSvg { path: glyph.path }
    }
}
