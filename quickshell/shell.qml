pragma ComponentBehavior: Bound
import Quickshell
import Quickshell.Io
import QtCore as Core
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "translations.js" as Translations

ShellRoot {
    id: root
    readonly property string systemLocale: Quickshell.env("CLEANIT_LANG")
        || Quickshell.env("LC_ALL") || Quickshell.env("LC_MESSAGES")
        || Quickshell.env("LANG") || Qt.locale().name
    readonly property string language: Translations.resolve(selectedLanguage || systemLocale)
    readonly property var languageOptions: [{ code: "", name: tr("systemLanguage") }]
        .concat(Translations.languages)
    readonly property var sections: [root.label("Storage"),
        root.label("Cleaning"), root.label("Scheduling")]
    property string selectedLanguage: ""
    property int section: 0
    readonly property alias cleaningScreen: cleaningLoader.item
    readonly property alias schedulingScreen: schedulingLoader.item
    property string currentWork: ""
    // True while the tray icon is registered. Closing the window then only hides it;
    // without a tray host, closing quits so Cleanit never runs unreachable.
    property bool trayReady: false
    property var backgroundWork: null
    readonly property string workLabel: currentWork || (backgroundWork
        ? label("Disk job running") : "")

    function ensureSection(index) {
        const loader = index === 1 ? cleaningLoader : index === 2 ? schedulingLoader : null
        if (loader && !loader.item && !loader.source.toString()) {
            const props = { theme: appTheme, engine: appEngine,
                            language: Qt.binding(() => root.language) }
            if (index === 2)
                props.observedWork = Qt.binding(() => root.backgroundWork)
            loader.setSource(index === 1 ? "Cleaning.qml" : "Scheduling.qml", props)
        }
    }
    onSectionChanged: ensureSection(section)

    function watchWork() {
        appEngine.call("work.watch", {}, (data, error) => {
            if (!error) {
                backgroundWork = data
                Qt.callLater(watchWork)
            }
        })
    }

    Component.onCompleted: {
        appEngine.call("work.status", {}, (data, error) => { if (!error) backgroundWork = data })
        watchWork()
    }

    function tr(key) { return Translations.translate(language, key) }
    function label(es, en) { return en === undefined ? Translations.screen(language, es)
            : language === "es" ? es : Translations.screen(language, en) }

    Theme { id: appTheme }
    Engine { id: appEngine; language: root.language }
    Process {
        command: ["/bin/sh", "-c", 'exec "$@"', "cleanit",
                  "/usr/bin/env", "CLEANIT_LANG=" + root.language, appEngine.binary, "tray"]
        running: Quickshell.env("QT_QPA_PLATFORM") !== "offscreen"
            && Quickshell.env("QT_QPA_PLATFORM") !== "minimal"
        stdout: SplitParser {
            onRead: line => {
                if (line === "activate")
                    window.activateFromTray()
                else if (line === "ready")
                    root.trayReady = true
                else if (line === "unavailable")
                    root.trayReady = false
                else if (line === "quit")
                    Qt.quit()
            }
        }
        onExited: root.trayReady = false
    }
    // Launching Cleanit again while it runs in the tray shows the existing window:
    // quickshell ipc -p <shell.qml> call cleanit open
    IpcHandler {
        target: "cleanit"
        function open(): void { window.showFromBackground() }
        function quit(): void { Qt.quit() }
    }
    Connections {
        target: root.cleaningScreen
        ignoreUnknownSignals: true
        function onBusyState(active, label) { root.currentWork = active ? label : "" }
    }
    Connections {
        target: root.schedulingScreen
        ignoreUnknownSignals: true
        function onBusyState(active, label) { root.currentWork = active ? label : "" }
    }

    Core.Settings {
        id: preferences
        location: Core.StandardPaths.writableLocation(Core.StandardPaths.GenericConfigLocation)
            + "/cleanit/preferences.ini"
        Component.onCompleted: {
            const saved = String(value("language", ""))
            if (Translations.languages.some(language => language.code === saved))
                root.selectedLanguage = saved
        }
    }

    FloatingWindow {
        id: window
        title: "Cleanit"
        implicitWidth: 1280
        implicitHeight: 800
        color: appTheme.background
        onClosed: {
            if (!root.trayReady)
                Qt.quit()
            // The compositor already destroyed the surface; keep `visible` in sync so
            // showing the window again creates a new one.
            visible = false
        }

        function showFromBackground() {
            visible = true
            Qt.callLater(() => windowFrame.Window.window?.requestActivate())
        }

        function activateFromTray() {
            if (visible && windowFrame.Window.window?.active) {
                visible = false
            } else {
                visible = true
                Qt.callLater(() => windowFrame.Window.window?.requestActivate())
            }
        }

        Rectangle {
            id: windowFrame
            anchors.fill: parent
            color: appTheme.background
            border.color: appTheme.accent
            border.width: 2

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 2
                spacing: 0

                Rectangle {
                    id: header
                    readonly property bool narrow: width < 850
                    Layout.fillWidth: true
                    implicitHeight: narrow ? 84 : 52
                    color: appTheme.surface

                    GridLayout {
                        anchors.fill: parent
                        anchors.leftMargin: header.narrow ? 10 : 18
                        anchors.rightMargin: header.narrow ? 10 : 18
                        columns: header.narrow ? 2 : 3
                        columnSpacing: header.narrow ? 6 : 28
                        rowSpacing: 0
                        flow: GridLayout.LeftToRight

                        AbstractButton {
                            id: brand
                            Layout.row: 0
                            Layout.column: 0
                            Layout.alignment: Qt.AlignVCenter
                            implicitHeight: 38
                            implicitWidth: 91
                            Accessible.name: "Cleanit · " + root.tr("language")
                            onClicked: languageMenu.open()
                            contentItem: RowLayout {
                                spacing: 10
                                Glyph {
                                    color: appTheme.accent
                                    implicitWidth: 18
                                    implicitHeight: 18
                                    stroke: 2
                                    path: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5"
                                }
                                Caption {
                                    theme: appTheme
                                    text: "cleanit"
                                    font.bold: true
                                    font.pixelSize: 15
                                    Layout.fillWidth: true
                                    verticalAlignment: Text.AlignVCenter
                                }
                            }
                            Menu {
                                id: languageMenu
                                y: brand.height
                                Repeater {
                                    model: root.languageOptions
                                    delegate: MenuItem {
                                        required property var modelData
                                        text: modelData.name
                                        checkable: true
                                        checked: root.selectedLanguage === modelData.code
                                        onTriggered: {
                                            root.selectedLanguage = modelData.code
                                            preferences.setValue("language", root.selectedLanguage)
                                            preferences.sync()
                                        }
                                    }
                                }
                            }
                        }

                        RowLayout {
                            Layout.row: header.narrow ? 1 : 0
                            Layout.column: header.narrow ? 0 : 1
                            Layout.columnSpan: header.narrow ? 2 : 1
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            spacing: header.narrow ? 0 : 4
                            Repeater {
                                model: root.sections
                                delegate: AbstractButton {
                                    id: nav
                                    required property string modelData
                                    required property int index
                                    Layout.fillHeight: true
                                    Layout.fillWidth: header.narrow
                                    implicitWidth: tabRow.implicitWidth + 28
                                    leftPadding: header.narrow ? 4 : 14
                                    rightPadding: leftPadding
                                    implicitHeight: header.narrow ? 40 : 50
                                    onClicked: root.section = index
                                    Accessible.name: modelData
                                    hoverEnabled: true
                                    background: Rectangle {
                                        color: nav.hovered ? appTheme.raised : "transparent"
                                        border.width: nav.visualFocus ? 2 : 0
                                        border.color: appTheme.accent
                                        Rectangle {
                                            anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom
                                            height: 2
                                            visible: root.section === nav.index
                                            color: appTheme.accent
                                        }
                                    }
                                    contentItem: RowLayout {
                                        id: tabRow
                                        spacing: 8
                                        Rectangle {
                                            visible: !header.narrow
                                            implicitWidth: 19
                                            implicitHeight: 17
                                            color: "transparent"
                                            border.color: appTheme.border
                                            Layout.alignment: Qt.AlignVCenter
                                            Caption {
                                                anchors.centerIn: parent
                                                theme: appTheme
                                                muted: true
                                                font.pixelSize: 11
                                                text: String(nav.index + 1)
                                            }
                                        }
                                        Caption {
                                            theme: appTheme
                                            text: nav.modelData
                                            font.bold: root.section === nav.index
                                            muted: root.section !== nav.index
                                            font.pixelSize: header.narrow ? 11 : 13
                                            verticalAlignment: Text.AlignVCenter
                                            horizontalAlignment: header.narrow ? Text.AlignHCenter : Text.AlignLeft
                                            Layout.fillWidth: true
                                        }
                                    }
                                }
                            }
                            Item { Layout.fillWidth: true; visible: !header.narrow }
                        }

                        Caption {
                            theme: appTheme
                            Layout.row: 0
                            Layout.column: header.narrow ? 1 : 2
                            Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
                            color: root.workLabel ? appTheme.accent : appTheme.muted
                            text: (root.workLabel ? "●  " + root.workLabel : root.label("●  No disk jobs running"))
                            font.pixelSize: header.narrow ? 10 : 12
                        }
                    }

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 1
                        color: appTheme.border
                    }
                }

                StackLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    currentIndex: root.section

                    Storage {
                        theme: appTheme
                        engine: appEngine
                        language: root.language
                        onBusyState: (active, label) => { root.currentWork = active ? label : "" }
                    }
                    Loader { id: cleaningLoader }
                    Loader { id: schedulingLoader }
                }
            }
        }

        Shortcut { sequence: "1"; onActivated: root.section = 0 }
        Shortcut { sequence: "2"; onActivated: root.section = 1 }
        Shortcut { sequence: "3"; onActivated: root.section = 2 }
        Shortcut { sequence: "Ctrl+,"; onActivated: languageMenu.open() }
    }
}
