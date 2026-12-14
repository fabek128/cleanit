pragma ComponentBehavior: Bound
// Copy this file and quickshell/*.qml into one temporary directory; change the
// App import below to import "." as App, then run quickshell -p catalog.qml.
// Quickshell restricts imports outside the selected config directory.
// Set CLEANIT_CATALOG_CAPTURE to a writable PNG path for an automatic capture.
import Quickshell
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "../quickshell" as App

ShellRoot {
    id: root
    readonly property bool errorCatalog: Quickshell.env("CLEANIT_CATALOG_MODE") === "errors"
    App.Theme { id: catalogTheme }
    FloatingWindow {
        id: window
        implicitWidth: root.errorCatalog ? 1280 : 1440
        implicitHeight: root.errorCatalog ? 800 : 1100
        color: catalogTheme.background
        Rectangle {
            id: specimen
            anchors.fill: parent; color: catalogTheme.background
            ColumnLayout {
                visible: root.errorCatalog
                anchors.fill: parent; anchors.margins: 24; spacing: 24
                App.Caption { theme: catalogTheme; text: "Errores, resultados parciales y estados vacíos"; font.bold: true; font.pixelSize: 22 }
                App.Caption { theme: catalogTheme; muted: true; text: "Cada mensaje indica qué pasó, qué se conserva y qué podés hacer." }
                GridLayout {
                    Layout.fillWidth: true; Layout.fillHeight: true
                    columns: 4; columnSpacing: 18; rowSpacing: 18
                    uniformCellWidths: true
                    Repeater {
                        model: [
                            ["SIN PERMISOS", "Carpeta sin permisos", "El tamaño mostrado omite las carpetas que no se pudieron leer.", "Ver carpetas omitidas"],
                            ["CANCELADO", "Escaneo cancelado", "Se conservan los resultados encontrados. Podés revisarlos o volver a analizar.", "Revisar lo encontrado"],
                            ["DESCONECTADO", "Volumen desconectado", "Cleanit conserva los resultados que alcanzó a leer.", "Actualizar unidades"],
                            ["MOTOR", "No se pudo iniciar el motor", "Verificá que Cleanit esté instalado y que el binario esté en el PATH.", "Reintentar"],
                            ["VACÍO", "Aún no hay tareas programadas", "Un escaneo programado solo genera un resumen.", "Crear escaneo programado"],
                            ["SIN RESULTADOS", "Ningún archivo cumple los filtros", "Editá los filtros para consultar otros resultados del análisis.", "Quitar filtros"],
                            ["VACÍO", "La Papelera está vacía", "Los archivos enviados desde Limpieza aparecen en la Papelera.", "Volver a Limpieza"],
                            ["EXCLUIDA", "Unidad de red excluida", "Las unidades de red se excluyen de los análisis de forma predeterminada.", "Incluir solo esta vez"]
                        ]
                        delegate: Rectangle {
                            id: card
                            required property int index
                            required property var modelData
                            Layout.fillWidth: true
                            Layout.preferredHeight: 240
                            color: catalogTheme.surface
                            border.color: index < 4 ? catalogTheme.warning : catalogTheme.border
                            ColumnLayout {
                                anchors.fill: parent; anchors.margins: 16; spacing: 12
                                App.Caption { theme: catalogTheme; text: card.modelData[0]; color: card.border.color; font.pixelSize: 11 }
                                App.Caption { theme: catalogTheme; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.modelData[1]; font.bold: true; font.pixelSize: 16 }
                                App.Caption { theme: catalogTheme; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: card.modelData[2] }
                                Item { Layout.fillHeight: true }
                                App.CleanButton { theme: catalogTheme; primary: card.index < 4; text: card.modelData[3] }
                            }
                        }
                    }
                }
            }
            ScrollView {
                id: scroller
                visible: !root.errorCatalog
                anchors.fill: parent; anchors.margins: 24; contentWidth: availableWidth; clip: true
                ColumnLayout {
                    width: scroller.availableWidth; spacing: 18
                    App.Caption { theme: catalogTheme; text: "Cleanit · catálogo de componentes"; font.bold: true; font.pixelSize: 23 }
                    App.Caption { theme: catalogTheme; muted: true; text: "Tema activo · componentes de producción · estados representativos" }
                    App.Caption { theme: catalogTheme; text: "Paleta"; font.bold: true; font.pixelSize: 16 }
                    GridLayout {
                        Layout.fillWidth: true; columns: 7; rowSpacing: 8; columnSpacing: 8
                        Repeater {
                            model: [
                                {name:"background", color:catalogTheme.background}, {name:"surface", color:catalogTheme.surface},
                                {name:"raised", color:catalogTheme.raised}, {name:"border", color:catalogTheme.border},
                                {name:"text", color:catalogTheme.text}, {name:"muted", color:catalogTheme.muted},
                                {name:"accent", color:catalogTheme.accent}, {name:"selected", color:catalogTheme.selected},
                                {name:"track", color:catalogTheme.track}, {name:"success", color:catalogTheme.success},
                                {name:"warning", color:catalogTheme.warning}, {name:"danger", color:catalogTheme.danger},
                                {name:"secondary", color:catalogTheme.secondary}, {name:"accentText", color:catalogTheme.accentText}
                            ]
                            delegate: ColumnLayout {
                                required property var modelData
                                Layout.fillWidth: true; spacing: 4
                                Rectangle { Layout.fillWidth: true; implicitHeight: 44; color: parent.modelData.color; border.color: catalogTheme.border }
                                App.Caption { theme: catalogTheme; text: parent.modelData.name; font.pixelSize: 11 }
                            }
                        }
                    }
                    Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: catalogTheme.border }
                    RowLayout {
                        Layout.fillWidth: true; spacing: 48
                        ColumnLayout {
                            Layout.fillWidth: true; spacing: 10
                            App.Caption { theme: catalogTheme; text: "Tipografía"; font.bold: true; font.pixelSize: 16 }
                            App.Caption { theme: catalogTheme; text: "Título de sección"; font.bold: true; font.pixelSize: 18 }
                            App.Caption { theme: catalogTheme; text: "Texto principal · 612 GB de 931 GB" }
                            App.Caption { theme: catalogTheme; text: "Texto secundario · 65 % usado"; muted: true }
                            RowLayout {
                                App.Glyph { path: "M3 12h18 M12 3v18"; color: catalogTheme.accent }
                                App.Glyph { path: "M4 12l5 5L20 6"; color: catalogTheme.success }
                                App.Glyph { path: "M5 5l14 14 M19 5L5 19"; color: catalogTheme.danger }
                                App.Caption { theme: catalogTheme; text: "Glyph · 16 px"; muted: true }
                            }
                        }
                        ColumnLayout {
                            Layout.fillWidth: true; spacing: 10
                            App.Caption { theme: catalogTheme; text: "Controles"; font.bold: true; font.pixelSize: 16 }
                            RowLayout {
                                App.CleanButton { theme: catalogTheme; text: "Principal"; primary: true }
                                App.CleanButton { theme: catalogTheme; text: "Secundario" }
                                App.CleanButton { theme: catalogTheme; text: "Desactivado"; enabled: false }
                                App.CleanButton { theme: catalogTheme; text: "Eliminar"; destructive: true }
                            }
                            App.Caption { theme: catalogTheme; text: "Estados de trabajo y avisos"; muted: true }
                        }
                    }
                    Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: catalogTheme.border }
                    RowLayout {
                        Layout.fillWidth: true; spacing: 32
                        ColumnLayout {
                            Layout.fillWidth: true; spacing: 9
                            App.Caption { theme: catalogTheme; text: "Uso y progreso"; font.bold: true; font.pixelSize: 16 }
                            App.Caption { theme: catalogTheme; text: "612 GB de 931 GB · 66 %"; muted: true }
                            Rectangle { Layout.fillWidth: true; implicitHeight: 8; color: catalogTheme.track; Rectangle { width: parent.width * 0.66; height: parent.height; color: catalogTheme.accent } }
                            App.Caption { theme: catalogTheme; text: "54,8 GB de 59,6 GB · 92 %"; muted: true }
                            Rectangle { Layout.fillWidth: true; implicitHeight: 8; color: catalogTheme.track; Rectangle { width: parent.width * 0.92; height: parent.height; color: catalogTheme.warning } }
                            ProgressBar { Layout.fillWidth: true; value: 0.62 }
                        }
                        ColumnLayout {
                            Layout.fillWidth: true; spacing: 8
                            App.Caption { theme: catalogTheme; text: "Estados representativos"; font.bold: true; font.pixelSize: 16 }
                            Rectangle {
                                Layout.fillWidth: true; implicitHeight: 46; color: catalogTheme.surface; border.color: catalogTheme.warning
                                App.Caption { theme: catalogTheme; anchors.centerIn: parent; color: catalogTheme.warning; text: "Resultado parcial · algunos elementos se omitieron" }
                            }
                            Rectangle {
                                Layout.fillWidth: true; implicitHeight: 46; color: catalogTheme.surface; border.color: catalogTheme.danger
                                App.Caption { theme: catalogTheme; anchors.centerIn: parent; color: catalogTheme.danger; text: "No se pudo completar la operación" }
                            }
                            App.Caption { theme: catalogTheme; muted: true; text: "No se encontraron archivos." }
                        }
                    }
                }
            }
        }
        Timer {
            running: !!Quickshell.env("CLEANIT_CATALOG_CAPTURE"); interval: 1000
            onTriggered: specimen.grabToImage(result => { result.saveToFile(Quickshell.env("CLEANIT_CATALOG_CAPTURE")); Qt.quit() })
        }
    }
}
