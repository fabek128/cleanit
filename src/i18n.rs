use std::env;

pub(crate) struct Messages {
    pub(crate) code: &'static str,
    pub(crate) usage: &'static str,
    pub(crate) invalid_argument: &'static str,
}

const ENGLISH: Messages = Messages {
    code: "en",
    usage: "Usage: cleanit help | cleanit status | cleanit --version",
    invalid_argument: "unrecognized argument",
};

const SPANISH: Messages = Messages {
    code: "es",
    usage: "Uso: cleanit help | cleanit status | cleanit --version",
    invalid_argument: "argumento no reconocido",
};

const LANGUAGES: &[(&str, &Messages)] = &[("en", &ENGLISH), ("es", &SPANISH)];

pub(crate) fn for_locale(locale: &str) -> &'static Messages {
    let code = locale
        .trim()
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    let base = code.split('-').next().unwrap_or_default();
    let find = |code: &str| {
        LANGUAGES
            .iter()
            .find(|(language, _)| language.eq_ignore_ascii_case(code))
            .map(|(_, messages)| *messages)
    };

    find(&code).or_else(|| find(base)).unwrap_or(&ENGLISH)
}

pub(crate) fn from_environment() -> &'static Messages {
    let locale = ["CLEANIT_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|key| env::var(key).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();

    for_locale(&locale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_regional_locales_and_defaults_to_english() {
        for locale in ["es", "es_AR.UTF-8", "ES-mx", "es_ES@euro"] {
            assert_eq!(for_locale(locale).usage, SPANISH.usage);
        }
        for locale in ["en_GB.UTF-8", "fr_FR.UTF-8", "C.UTF-8", ""] {
            assert_eq!(for_locale(locale).usage, ENGLISH.usage);
        }
    }
}
