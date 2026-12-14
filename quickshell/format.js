.pragma library

function bytes(value, language) {
    if (value === null || value === undefined)
        return "—"
    let number = Number(value)
    const units = ["B", "KB", "MB", "GB", "TB", "PB"]
    let unit = 0
    while (number >= 1000 && unit < units.length - 1) {
        number /= 1000
        ++unit
    }
    return number.toLocaleString(Qt.locale(language), "f", number < 10 && unit > 0 ? 1 : 0)
        + " " + units[unit]
}

function at(value, language) {
    if (!value)
        return "—"
    const locale = Qt.locale(language)
    const shortFormat = 1 // QLocale::ShortFormat
    return new Date(Number(value) * 1000).toLocaleString(locale, locale.dateTimeFormat(shortFormat))
}
