import QtQuick
import Quickshell
import Quickshell.Io

QtObject {
    id: theme
    readonly property string appearance: Quickshell.env("CLEANIT_APPEARANCE")
    readonly property var active: appearance ? ({}) : parseColors(source.text())
    readonly property bool light: appearance === "light" ||
        (!appearance && Boolean(active.background) && isLight(active.background))
    readonly property string font: Quickshell.env("CLEANIT_FONT") || (appearance ? "JetBrains Mono" : "monospace")

    readonly property color background: active.background || (light ? "#e9eaf0" : "#1a1b26")
    readonly property bool customPalette: Boolean(active.background) &&
        !Qt.colorEqual(active.background, "#1a1b26") && !Qt.colorEqual(active.background, "#e9eaf0")
    readonly property color surface: customPalette ? Qt.lighter(background, light ? 1.04 : 1.16)
        : (light ? "#f4f5f9" : "#1f2335")
    readonly property color raised: light ? "#ffffff" : "#24283b"
    readonly property color border: light ? "#c3c7d6" : "#3b4261"
    readonly property color text: active.foreground || (light ? "#1a1b26" : "#c0caf5")
    readonly property color secondary: light ? "#343b58" : "#a9b1d6"
    readonly property color muted: light ? "#565d7e" : "#9aa1c6"
    readonly property color accent: active.accent || (light ? "#2f5bd0" : "#7aa2f7")
    readonly property color accentText: light ? "#ffffff" : "#16161e"
    readonly property color selected: light ? "#dbe3fb" : "#283457"
    readonly property color track: light ? "#d6d9e4" : "#2f3549"
    readonly property color warning: light ? "#7f5300" : "#e0af68"
    readonly property color danger: light ? "#b0243e" : "#f7768e"
    readonly property color success: light ? "#36661a" : "#9ece6a"

    function isLight(color) {
        const rgb = Qt.color(color)
        return (rgb.r * 0.2126 + rgb.g * 0.7152 + rgb.b * 0.0722) > 0.6
    }

    function parseColors(content) {
        const entries = {}
        for (const line of content.split("\n")) {
            const match = /^\s*([a-zA-Z0-9_]+)\s*=\s*["'](#[a-fA-F0-9]{6})["']/.exec(line)
            if (match)
                entries[match[1]] = match[2]
        }
        return entries
    }

    property FileView source: FileView {
        path: (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config")
            + "/omarchy/current/theme/colors.toml"
        watchChanges: true
        printErrors: false
        onFileChanged: reload()
    }
}
