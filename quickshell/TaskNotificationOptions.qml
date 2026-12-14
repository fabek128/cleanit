import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: options
    required property Theme theme
    required property string executionLabel
    required property string resultLabel
    property alias notifyExecution: execution.checked
    property alias notifyResult: result.checked

    CleanCheck {
        id: execution
        theme: options.theme
        text: options.executionLabel
    }
    CleanCheck {
        id: result
        theme: options.theme
        text: options.resultLabel
    }
}
