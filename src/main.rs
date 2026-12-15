//! Cleanit: almacenamiento y mantenimiento en Linux.
//!
//! Uso:
//!   cleanit status      Imprime el estado en formato `clave=valor`, una línea por clave.
//!   cleanit --version   Imprime la versión del binario.
//!
//!   cleanit help        Describe los comandos para personas y agentes (ver `cli`).
//!
//!   cleanit api OP [JSON|-]   Ejecuta una operación del motor.

use std::env;
use std::fs;
use std::process::ExitCode;

mod agent_database;
mod agents;
mod api;
mod cleaning;
mod cli;
mod explore;
mod groups;
mod i18n;
mod inventory;
mod llm;
mod paths;
mod rules;
mod schedule;
mod service;
mod systemd;
mod trash;
mod tray;
mod work;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const OS_RELEASE_PATH: &str = "/etc/os-release";

/// Estado observado del sistema, en modo solo lectura.
#[derive(Debug, PartialEq, Eq)]
struct Status {
    version: &'static str,
    state: &'static str,
    os: String,
}

/// Extrae `PRETTY_NAME` desde el contenido de `os-release`.
fn parse_pretty_name(contents: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let value = line.strip_prefix("PRETTY_NAME=")?;
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    })
}

fn collect_status() -> Status {
    let os = fs::read_to_string(OS_RELEASE_PATH)
        .ok()
        .and_then(|c| parse_pretty_name(&c))
        .unwrap_or_else(|| "desconocido".to_string());

    Status {
        version: VERSION,
        state: "ready",
        os,
    }
}

fn render_status(status: &Status) -> String {
    format!(
        "state={}\nversion={}\nos={}\n",
        status.state, status.version, status.os
    )
}

fn run(args: &[String], messages: &i18n::Messages) -> Result<String, String> {
    match args.first().map(String::as_str) {
        Some("status") if args.len() == 1 => Ok(render_status(&collect_status())),
        Some("--version") | Some("-V") if args.len() == 1 => Ok(format!("cleanit {VERSION}\n")),
        Some("--help") | Some("-h") if args.len() == 1 => Ok(cli::HELP.to_string()),
        Some(other) => Err(format!(
            "{}: `{other}`. {}",
            messages.invalid_argument, messages.usage
        )),
        None => Err(messages.usage.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if matches!(args.as_slice(), [arg] if arg == "tray") {
        if let Err(error) = work::exit_with_parent()
            .and_then(|()| tray::run(tray::print_event).map_err(|error| error.to_string()))
        {
            eprintln!("cleanit tray: {error}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    if let [command, shell] = args.as_slice() {
        if command == "service-run" {
            return match service::run(std::path::Path::new(shell)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("cleanit.service: {error}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    if args.first().is_some_and(|arg| arg == "api") {
        return api::run(&args[1..]);
    }
    if args.first().is_some_and(|arg| cli::handles(arg)) {
        return cli::run(&args);
    }
    match run(&args, i18n::from_environment()) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("cleanit: {msg}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_pretty_name() {
        let sample = "NAME=\"Debian\"\nPRETTY_NAME=\"Debian GNU/Linux 12 (bookworm)\"\n";
        assert_eq!(
            parse_pretty_name(sample).as_deref(),
            Some("Debian GNU/Linux 12 (bookworm)")
        );
    }

    #[test]
    fn missing_pretty_name_returns_none() {
        assert_eq!(parse_pretty_name("NAME=Linux\n"), None);
        assert_eq!(parse_pretty_name("PRETTY_NAME=\"\"\n"), None);
    }

    #[test]
    fn status_render_has_expected_keys() {
        let status = Status {
            version: "0.1.0",
            state: "ready",
            os: "Test OS".to_string(),
        };
        assert_eq!(
            render_status(&status),
            "state=ready\nversion=0.1.0\nos=Test OS\n"
        );
    }

    #[test]
    fn version_flag_prints_package_version() {
        let out = run(&["--version".to_string()], i18n::for_locale("en")).expect("version ok");
        assert_eq!(out, format!("cleanit {VERSION}\n"));
    }

    #[test]
    fn status_command_is_read_only_and_ready() {
        let args = ["status".to_string()];
        let out = run(&args, i18n::for_locale("en")).expect("status ok");
        assert!(out.starts_with("state=ready\n"));
        assert!(out.contains(&format!("version={VERSION}\n")));
        assert_eq!(run(&args, i18n::for_locale("es")).expect("status ok"), out);
    }

    #[test]
    fn argument_errors_are_localized() {
        let args = ["bogus".to_string()];
        let en = i18n::for_locale("en");
        let es = i18n::for_locale("es");
        assert_eq!(
            run(&args, en).unwrap_err(),
            "unrecognized argument: `bogus`. Usage: cleanit help | cleanit status | cleanit --version"
        );
        assert_eq!(
            run(&args, es).unwrap_err(),
            "argumento no reconocido: `bogus`. Uso: cleanit help | cleanit status | cleanit --version"
        );
        assert_eq!(run(&[], en).unwrap_err(), en.usage);
        assert_eq!(run(&[], es).unwrap_err(), es.usage);
    }
}
