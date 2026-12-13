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
