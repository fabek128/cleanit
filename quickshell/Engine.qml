pragma ComponentBehavior: Bound
import QtQml
import Quickshell
import Quickshell.Io
import "translations.js" as Translations

QtObject {
    id: engine
    property string language: "en"
    readonly property string binary: Quickshell.env("CLEANIT_BIN") || "cleanit"

    function call(operation, payload, completed, progress) {
        const request = requestType.createObject(engine, {
            operation: operation,
            payload: payload || {},
            completed: completed,
            progress: progress
        }) as Process
        request.running = true
        return request
    }

    property Component requestType: Component {
        Process {
            id: request
            required property string operation
            required property var payload
            required property var completed
            property var progress
            property var result: null

            command: ["/bin/sh", "-c", 'exec "$@"', "cleanit",
                      "/usr/bin/env", "CLEANIT_LANG=" + engine.language, engine.binary,
                      "api", operation, JSON.stringify(payload)]

            stdout: SplitParser {
                onRead: line => {
                    try {
                        const message = JSON.parse(line)
                        if (message.version !== 1 || message.operation !== request.operation)
                            return
                        if (message.event === "progress" && request.progress)
                            request.progress(message.data)
                        if (typeof message.ok === "boolean")
                            request.result = message
                    } catch (error) {
                        console.warn("Cleanit protocol:", error)
                    }
                }
            }

            stderr: StdioCollector { id: diagnostic }

            onExited: (code, status) => {
                if (completed) {
                    if (result && result.ok && code === 0 && status === 0)
                        completed(result.data, null)
                    else {
                        const reason = result?.error || {
                            code: "engine-unavailable", detail: diagnostic.text.trim() || String(code)
                        }
                        const key = reason.code === "operation-failed" ? reason.detail : reason.code
                        completed(null, { code: reason.code, detail: Translations.error(engine.language, key),
                                          technical: reason.detail })
                    }
                }
                destroy()
            }
        }
    }
}
