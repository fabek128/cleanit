// Cleanit — ventana única de estado (solo lectura).
// Invoca el binario `cleanit status` una sola vez al iniciar. No hay Timer ni polling.
// Ruta del binario: variable de entorno CLEANIT_BIN; si no existe, `cleanit` del PATH.

import Quickshell
import Quickshell.Io
import QtQuick
import QtQuick.Layouts

ShellRoot {
    id: root

    readonly property string binary: Quickshell.env("CLEANIT_BIN") || "cleanit"
    property string statusText: ""
    property string errorText: ""
    property bool loading: true

    FloatingWindow {
        id: win
        title: "Cleanit"
        implicitWidth: 460
        implicitHeight: 260
        color: "#1e1e2e"

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 20
            spacing: 12

            Text {
                text: "Cleanit"
                color: "#cdd6f4"
                font.pixelSize: 22
                font.bold: true
            }

            Text {
                visible: root.loading
                text: "Consultando estado…"
                color: "#a6adc8"
                font.pixelSize: 14
            }

            Text {
                visible: !root.loading && root.errorText === ""
                text: root.statusText
                color: "#a6e3a1"
                font.family: "monospace"
                font.pixelSize: 13
                wrapMode: Text.WordWrap
                Layout.fillWidth: true
            }

            Text {
                visible: !root.loading && root.errorText !== ""
                text: root.errorText
                color: "#f38ba8"
                font.pixelSize: 14
                wrapMode: Text.WordWrap
                Layout.fillWidth: true
            }

            Item { Layout.fillHeight: true }
        }
    }

    // Proceso único: se lanza una vez al cargar y no se reinicia.
    Process {
        id: statusProcess
        // Se usa /bin/sh como envoltorio para que el proceso siempre arranque y
        // `onExited` se emita también si el binario no existe (sh sale con 127).
        // La ruta se pasa como argumento posicional, sin interpolar texto.
        command: ["/bin/sh", "-c", "exec \"$1\" status", "cleanit", root.binary]
        running: true

        stdout: StdioCollector {
            id: out
        }
        stderr: StdioCollector {
            id: err
        }

        onExited: (exitCode, exitStatus) => {
            root.loading = false
            if (exitCode === 0 && out.text.trim() !== "") {
                root.statusText = out.text.trim()
                root.errorText = ""
            } else {
                const detail = err.text.trim()
                root.statusText = ""
                root.errorText = "No se pudo obtener el estado de Cleanit.\n"
                    + "Verificá que el binario `cleanit` esté compilado y accesible.\n"
                    + "Podés indicar su ruta con la variable CLEANIT_BIN.\n"
                    + (detail !== "" ? "Detalle: " + detail : "Código de salida: " + exitCode)
            }
        }
    }
}
