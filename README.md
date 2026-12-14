# Cleanit

> **Estado pre-alpha.** Cleanit está en desarrollo y no debe usarse en entornos de producción.

Cleanit es una aplicación nativa de mantenimiento para Omarchy. Usa Rust para consultar y procesar archivos y Quickshell/QML para la interfaz.

| Sección | Funciones |
| --- | --- |
| Almacenamiento | Inventario de dispositivos, particiones y montajes. Capacidad, detalle y análisis de carpetas a pedido. |
| Limpieza | Revisión de temporales, cachés reconocidas, archivos personales, artefactos de desarrollo y papelera. |
| Programación | Escaneos programados, reglas de temporales, simulaciones, historial y preferencias de avisos. |

Las referencias visuales, la especificación y el [plan de cinco fases](docs/plan-implementacion.md) están en `docs/`.

## Compilar y abrir

Requisitos de compilación: Rust con Cargo. La interfaz necesita Quickshell y sus módulos Qt 6. Para consultas complementarias se usan `lsblk` y `xdg-open` si están disponibles. La programación usa systemd de usuario y las notificaciones usan `notify-send`.

```sh
cargo fmt --check
cargo test
cargo build --release
CLEANIT_BIN="$PWD/target/release/cleanit" quickshell -p "$PWD/quickshell/shell.qml"
```

Si omitís `CLEANIT_BIN`, la ventana busca `cleanit` en el `PATH`. Para verificar la carga sin escritorio podés iniciar Quickshell con `QT_QPA_PLATFORM=offscreen` y `QT_QUICK_BACKEND=software`, redirigiendo los directorios XDG a una ubicación temporal. En la ventana, **1**, **2** y **3** cambian de sección. **F5** actualiza Almacenamiento.

## Idiomas / Languages

Abrí el menú de la marca Cleanit o usá **Ctrl+,** para elegir **Español**, **English** o **Idioma del sistema / System language**. La elección se aplica en el momento y se guarda en `$XDG_CONFIG_HOME/cleanit/preferences.ini` (por defecto, `~/.config/cleanit/preferences.ini`).

Con **Idioma del sistema**, Cleanit consulta `CLEANIT_LANG`, `LC_ALL`, `LC_MESSAGES` y `LANG`, en ese orden. Un locale como `es_AR.UTF-8` usa español. El idioma de respaldo es inglés. Los diagnósticos humanos del binario también consultan ese entorno.

Para agregar un idioma, registrá su código y nombre en `quickshell/translations.js`, agregá su catálogo a `messages`, `screens` y `errors`, e incluí el mismo código en `src/i18n.rs`.

## Operaciones de mantenimiento

- Los análisis se inician a pedido. Elegí una carpeta o una ubicación reconocida y revisá las entradas antes de confirmar su envío a la papelera.
- Las rutas de temporales y cachés que el motor acepta se muestran en sus categorías. La revisión permite seleccionar todo un grupo o excluir elementos individuales. Para artefactos de desarrollo, elegí un directorio `target` o `node_modules` con el archivo de proyecto correspondiente.
- El vaciado permanente se confirma por separado y opera sobre las entradas seleccionadas de la papelera del usuario. Cleanit busca un destino seguro en el volumen correspondiente y omite los elementos cuyo volumen carezca de uno.
- La programación arranca inactiva. Creá una tarea, ejecutá su simulación y activá la revisión simulada. Las reglas automáticas se limitan a temporales propios en ubicaciones reconocidas, como `/tmp`, `/var/tmp` y el directorio temporal de Cleanit bajo `$XDG_CACHE_HOME/cleanit/tmp`. Los temporizadores se guardan como unidades de systemd del usuario con nombres de Cleanit.

## Terminal

```sh
./target/release/cleanit --version
./target/release/cleanit status
./target/release/cleanit api inventory
./target/release/cleanit api folders
./target/release/cleanit api schedule.list
```

`status` conserva sus claves `state`, `version` y `os`. El motor de la interfaz se invoca con `cleanit api OPERACIÓN [JSON|-]`. Con `-`, lee el objeto desde stdin. Las respuestas identifican la versión, operación y resultado. Las operaciones largas pueden emitir eventos NDJSON antes de la respuesta terminal.

## Comparación visual reproducible

Con el binario compilado, `pdftoppm` e ImageMagick instalados, ejecutá:

```sh
python3 tests/visual_check.py /tmp/cleanit-comparaciones
```

El script compara las 15 láminas con capturas en un entorno aislado. El [registro de validación](docs/validacion.md) documenta las pruebas, mediciones y diferencias pendientes. Las láminas 14 y 15 se cotejan con catálogos representativos de estados y componentes. El archivo `pixel-scores.tsv` registra el porcentaje bruto de píxeles cuya diferencia máxima es de 8 por canal RGB. Ese porcentaje incluye el rasterizado de texto y las diferencias de los datos de prueba.
