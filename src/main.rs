//! Cleanit: núcleo de estado de solo lectura.
//!
//! Uso:
//!   cleanit status      Imprime el estado en formato `clave=valor`, una línea por clave.
//!   cleanit --version   Imprime la versión del binario.
//!
//! Este binario no borra, no escribe en disco, no abre red y no crea procesos
//! en segundo plano. Solo lee metadatos básicos del sistema.

use std::env;
use std::fs;
use std::process::ExitCode;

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

fn run(args: &[String]) -> Result<String, String> {
    match args.first().map(String::as_str) {
        None | Some("status") if args.len() <= 1 => Ok(render_status(&collect_status())),
        Some("--version") | Some("-V") if args.len() == 1 => Ok(format!("cleanit {VERSION}\n")),
        Some(other) => Err(format!(
            "argumento no reconocido: `{other}`. Uso: cleanit status | cleanit --version"
        )),
        None => Err("uso: cleanit status | cleanit --version".to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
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
        let out = run(&["--version".to_string()]).expect("version ok");
        assert_eq!(out, format!("cleanit {VERSION}\n"));
    }

    #[test]
    fn status_command_is_read_only_and_ready() {
        let out = run(&["status".to_string()]).expect("status ok");
        assert!(out.starts_with("state=ready\n"));
        assert!(out.contains(&format!("version={VERSION}\n")));
    }

    #[test]
    fn unknown_argument_is_error() {
        assert!(run(&["clean".to_string()]).is_err());
        assert!(run(&[]).is_err());
    }
}
