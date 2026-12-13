# Cleanit

**Keep your Linux clean.**

Cleanit is a lightweight, native system maintenance tool for Omarchy Linux.
Built with Rust and Quickshell, it aims to make it easy to see what takes up
disk space and decide what to remove from a fast, minimal graphical interface.

## Planned features

- **System and cache cleaning:** Remove temporary files and clear application and system caches.
- **Package cleaning:** Remove orphaned packages and unused Pacman cache entries.
- **Log and trash cleaning:** Review old system logs and manage or empty the trash.
- **Disk analysis:** Identify large files and directories.
- **Developer cleaning:** Clear development caches and build artifacts.
- **Scheduled cleaning:** Run maintenance on a schedule you configure.
- **Smart scan:** Preview what can be removed and how much space it could reclaim before deleting anything.

## Current state (fase inicial)

Esta versión solo implementa un binario de **estado y versión de solo lectura** y una
ventana Quickshell que lo consulta una vez al iniciar. No borra, no escanea, no usa
privilegios, no instala demonios ni tareas programadas y no toca `~/.config` ni Omarchy.

| Componente | Ruta | Descripción |
|------------|------|-------------|
| Binario Rust | `src/main.rs`, `Cargo.toml` | Sin dependencias externas. Subcomandos `status` y `--version`. |
| Interfaz Quickshell | `quickshell/shell.qml` | Una ventana «Cleanit». Lanza `cleanit status` una vez, sin polling. |

## Compilación y verificación

Requisitos: toolchain de Rust (`cargo`, `rustc`) y Quickshell. Ejecutar desde la raíz del repositorio:

```sh
cargo fmt --check
cargo check
cargo test
cargo build --release
./target/release/cleanit --version
./target/release/cleanit status
```

Salida esperada de `status` (ejemplo):

```text
state=ready
version=0.1.0
os=Debian GNU/Linux 12 (bookworm)
```

`status` no tiene un camino de error propio: siempre imprime el estado y sale con código `0`.
El código de salida `2` aplica solo a argumentos no reconocidos o ausentes, con un mensaje en `stderr`.
Si el binario falta o no puede ejecutarse, la ventana Quickshell muestra un error legible.

## Lanzamiento de la interfaz

La ventana localiza el binario así:

1. Variable de entorno `CLEANIT_BIN`, si está definida (ruta absoluta al binario).
2. En su defecto, `cleanit` resuelto desde el `PATH`.

```sh
cargo build --release
CLEANIT_BIN="$PWD/target/release/cleanit" quickshell -p "$PWD/quickshell/shell.qml"
```

Si el binario falta o falla, la ventana muestra un mensaje de error legible con la
indicación de usar `CLEANIT_BIN`.

> Nota: la ejecución de Quickshell requiere un entorno gráfico Wayland. Las pruebas de
> carga en entornos descartables deben documentarse por separado.

## Technology stack

- **Rust** — Core engine and system operations.
- **Quickshell and QML / Qt 6** — Native graphical interface.
- **Wayland and Hyprland** — Desktop integration.

## Design principles

- Feel at home on Omarchy.
- Run quickly, use minimal resources, and avoid unnecessary background processes.
- Show what will be removed and give users control over every destructive action.

## Project status

Cleanit is in early development. The features above are planned.

---

**Cleanit — Clean system. Better experience.**
