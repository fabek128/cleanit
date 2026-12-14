# Validación de Cleanit

## Pruebas funcionales

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
python3 tests/ui_smoke.py
python3 tests/visual_check.py /tmp/cleanit-comparaciones
```

Las pruebas de Rust cubren los contratos CLI, los filtros sin nuevo recorrido, la selección agrupada con exclusiones individuales, el descarte de archivos que cambian después de la vista previa, la disponibilidad de papelera por volumen y la separación entre mover a Papelera y vaciarla de forma permanente. La prueba de Quickshell abre las tres secciones, cambia de español a inglés y ejecuta una limpieza agrupada sobre un archivo descartable con directorios XDG aislados.

Los casos de programación prueban la generación y activación de unidades mediante un ejecutable de prueba que representa `systemctl`, los horarios, la exclusión de trabajos superpuestos, la espera acotada y la cancelación. La prueba no instala temporizadores reales ni activa reglas del usuario.

## Mediciones preliminares

Las mediciones se hicieron en Linux aarch64, con Quickshell 0.3.2, backend gráfico `offscreen` y renderizado por software. Las 100.000 entradas se crearon en `tmpfs`. Esta medición no sustituye una sesión Wayland con SSD local.

| Medida | Resultado observado |
| --- | --- |
| Escaneo de 100.000 entradas | 0,56 s y 29,6 MiB de RSS pico |
| Cancelación de ese volumen de trabajo | 4,4 ms y 717 entradas parciales conservadas |
| Disponibilidad del inventario con arranque caliente | p95 de 122 ms en nueve ejecuciones |
| Ventana en reposo durante 60 s | 0 % de CPU medida y 34,2 MiB adicionales frente a una ventana Quickshell vacía |
| Cierre normal tras reposo | Cero procesos observadores activos al comprobar un segundo después |

## Comparación con el diseño

El script genera una comparación por lámina y un TSV con la diferencia bruta en RGB. Las láminas 1–13 muestran vistas reales de la aplicación con datos de prueba. Las láminas 14 y 15 muestran catálogos de estados y componentes QML. Para los diálogos se compone la captura del contenido real de QML sobre un fondo oscurecido.

La comparación sigue por debajo del objetivo de fidelidad del plan. Quedan diferencias de geometría, densidad, tipografía y composición de diálogos. La confirmación de volumen sin papelera permite omitir los elementos afectados. El borrado permanente se ofrece sobre elementos que ya están en la Papelera mediante una confirmación separada, por lo que la opción alternativa de borrado directo de las láminas 8–9 queda pendiente de aceptación.
