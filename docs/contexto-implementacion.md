# Contexto para implementar Cleanit

Cleanit es una aplicación nativa para Omarchy. El objetivo es reproducir las pantallas de referencia con datos y operaciones reales, respetando el orden de trabajo que pidió el usuario. Primero se completa y verifica el núcleo en Rust. Después se construyen las pantallas en Quickshell/QML sobre sus contratos. La implementación incluye Almacenamiento, Limpieza y Programación completos, con variantes de tema, estados transitorios, errores y resultados parciales.

## Fuentes y punto de partida

- [Diseño HTML](Cleanit%20%E2%80%94%20UI%20para%20Omarchy.html). Referencia para texto, composición, espaciado, íconos, estilos y proporciones. El archivo contiene 15 documentos HTML empaquetados. El bloque `__bundler/template` identifica el orden y las dimensiones, y `__bundler/manifest` contiene los documentos comprimidos con gzip y codificados en Base64, por UUID. Cada lámina también tiene un bloque interno `__bundler/template` con el HTML y los estilos de sus componentes. Extraerlos en un directorio temporal para inspeccionarlos y renderizar el HTML completo para comparar.
- [Diseño PDF](Cleanit%20%E2%80%94%20UI%20para%20Omarchy.pdf). Referencia visual paginada de las mismas 15 láminas. Usar las páginas para contrastar las capturas y detectar diferencias de composición. Medir tamaños en los viewports CSS del HTML.
- [Especificación funcional](especificacion.md). Define comportamiento, integridad, privacidad, rendimiento y límites de las operaciones.
- [Estado actual](../README.md). El binario en `src/main.rs` expone `status` y `--version`, y la ventana en `quickshell/shell.qml` hace una consulta de estado. La localización en curso está en `src/i18n.rs` y `quickshell/translations.js`. Preservar inglés, español, preferencia persistida, elección de idioma del sistema y compatibilidad de la interfaz de terminal. Las funciones previstas en los documentos todavía deben desarrollarse.

## Inventario de referencia

| Lámina | Vista o estado | Dimensiones CSS |
| --- | --- | --- |
| 1 | Almacenamiento oscuro con detalle de partición y capacidad compartida | 1280 × 800 |
| 2 | Almacenamiento claro | 1280 × 800 |
| 3 | Almacenamiento con carpeta analizada, filtros y principales consumidores | 1280 × 800 |
| 4 | Ventana estrecha con detalle de carpeta, navegación Atrás y Escape | 480 × 860 |
| 5 | Limpieza oscura, revisión de selección, grupos, impacto y detalle | 1280 × 800 |
| 6 | Limpieza clara, revisión de selección | 1280 × 800 |
| 7 | Limpieza, análisis en curso con contadores, resultados parciales y cancelación | 1280 × 800 |
| 8 | Limpieza, diálogo de confirmación y elección de destino | 1280 × 800 |
| 9 | Limpieza, elementos para los que la papelera no está disponible | 1280 × 800 |
| 10 | Limpieza, resumen de ejecución parcial y acciones posteriores | 1280 × 800 |
| 11 | Programación oscura con trabajo activo, reglas, historial y notificaciones | 1280 × 800 |
| 12 | Programación clara | 1280 × 800 |
| 13 | Programación, simulación previa a activar una regla | 1280 × 800 |
| 14 | Ocho estados de error, vacío y exclusión para integrar en sus vistas | 1280 × 800 |
| 15 | Sistema de diseño y estados de los componentes para verificar con un catálogo de pruebas | 1440 × 1100 |

La lámina 14 muestra falta de permisos, escaneo cancelado, volumen desconectado, fallo de inicio del motor, programación vacía, filtros sin coincidencias, papelera vacía y unidad de red excluida. Las últimas dos láminas son referencias de componentes que deben aparecer en sus vistas correspondientes y poder verificarse en un entorno de pruebas.

## Condiciones de implementación

- La ventana de producción funciona con inventario, rutas y resultados reales. Las capturas de comparación usan datos deterministas que reproducen el contenido de las láminas, incluyendo reloj, orden, selección, tema, idioma y estado de la operación.
- El diseño de referencia se verifica en español con los temas exactos, fuente monoespaciada, iconografía, densidad, bordes, jerarquía y escala de las láminas. Para inglés, verificar el mismo diseño con textos completos y navegación equivalente. Los assets, CSS y tokens del HTML sirven para reconstruir los componentes nativos. El tema de Omarchy se lee sin modificar su configuración.
- El motor mantiene independientes el inventario, el análisis a pedido, la limpieza y la programación. La interfaz recibe datos tipados, códigos de estado y eventos que puede traducir, con un único trabajo de disco activo por usuario desde cualquier punto de entrada.
- Revalidar identidad y elegibilidad antes de tocar archivos. Preservar resultados parciales ante errores, cancelación o desconexión. Las operaciones de escaneo son de solo lectura y los archivos personales se mantienen fuera de la automatización.
- Alinear la lámina 9 con la especificación. Una solicitud de enviar a la papelera conserva ese destino. Si no admite ciertos elementos, se muestran el motivo y los elementos afectados. El borrado permanente, donde el alcance lo permita, requiere una acción nueva, deliberada y confirmada sobre un conjunto revalidado.
- La cola de las láminas 11–13 exige distinguir una espera de la sesión actual de una ejecución atrasada de otra sesión. Aplicar ejecución exclusiva y evitar el arranque sorpresivo de trabajos atrasados.
- Integrar el control de idioma en un acceso secundario que preserve la barra superior de las láminas. La ubicación exacta del acceso y el comportamiento de navegación en anchos intermedios se cierran con criterios visuales y de teclado antes de construir las pantallas.

## Valores geométricos comprobados

Los estilos HTML fijan un borde de ventana activa de 2 px y usan JetBrains Mono en las referencias. El panel de partición de la lámina 1 mide 420 px. En la lámina 5, la columna de categorías mide 290 px y la vista previa de grupo, 330 px. El panel de historial y notificaciones de la lámina 11 mide 380 px. Estos valores corresponden a sus viewports de referencia y deben cotejarse junto con las alturas, márgenes, espaciados y estados interactivos de cada lámina.
