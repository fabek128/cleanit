# Cleanit — Especificación funcional y técnica

**Estado:** propuesta de producto. El repositorio ya contiene un prototipo en Rust y Quickshell que muestra un estado de solo lectura; las funciones descritas aquí son el alcance previsto.

## 1. Propósito

Cleanit es una extensión de escritorio para Omarchy Linux. Su objetivo es mostrar dónde se ocupa el almacenamiento, ayudar a recuperar espacio y permitir que el usuario programe tareas de mantenimiento sencillas. La prioridad es que se sienta parte de Omarchy y que, cuando no se esté usando, no consuma CPU ni mantenga un proceso propio en memoria.

La vista principal debe responder tres preguntas: **¿cuánto espacio tengo?**, **¿qué lo está ocupando?** y **¿qué puedo liberar con seguridad?**

## 2. Funciones

### Almacenamiento: unidades y particiones

- Mostrar las unidades físicas detectadas y, debajo de cada una, sus particiones o asignaciones de almacenamiento. Distinguir discos internos, unidades extraíbles y volúmenes lógicos; indicar cuándo una partición está montada, sin montar o es de solo lectura.
- Representar el espacio con una barra de uso por sistema de archivos. La selección abre un panel con capacidad total, espacio usado, disponible, punto de montaje, formato (`ext4`, `btrfs`, etc.) y, si se conoce, etiqueta, dispositivo y tipo de conexión.
- Cuando varias rutas comparten almacenamiento —por ejemplo, subvolúmenes Btrfs— mostrar que comparten capacidad y evitar sumar el mismo espacio varias veces. No estimar el uso de un volumen desmontado como si estuviera vacío.
- Actualizar al abrir la pantalla, a pedido y ante eventos de montaje disponibles mientras la vista esté abierta. Las unidades extraíbles y de red se pueden ver, pero quedan fuera de los escaneos por defecto. Cleanit no administra particiones ni monta volúmenes.

### Carpetas: propiedades y análisis

- Acceso directo a Escritorio, Documentos, Descargas, Imágenes, Música y Vídeos según la configuración XDG del usuario, sin asumir nombres o rutas en inglés. Se podrá seleccionar también una carpeta propia.
- Mostrar ruta, tipo, fecha de modificación y, tras un escaneo a pedido, cantidad de archivos y subcarpetas, tamaño lógico y espacio asignado en disco cuando sea posible distinguirlos. El cálculo debe indicar si es parcial por permisos, cancelación o un volumen desconectado.
- Navegar por los principales consumidores de espacio con una lista ordenable por tamaño, fecha o categoría. Al seleccionar un elemento, poder abrir su ubicación en el gestor de archivos. Ofrecer filtros por antigüedad, tipo y tamaño sin volver a recorrer la carpeta si el resultado disponible alcanza.
- Mostrar la fecha del último cálculo. Al navegar, reutilizar los resultados recientes; un nuevo escaneo debe ser explícito o programado.

### Limpieza de temporales y archivos personales

| Categoría | Qué ofrece Cleanit | Acción predeterminada |
|---|---|---|
| Temporales del usuario | Detectar archivos propios en ubicaciones temporales de usuario reconocidas, con reglas de antigüedad. Excluir sockets, archivos de bloqueo y otros elementos no regulares. | Vista previa; eliminación seleccionada. La automatización requiere activar una regla específica. |
| Cachés regenerables | Mostrar cachés de usuario reconocidas, agrupadas por aplicación. Explicar si se regeneran y qué se puede perder; excluir configuraciones, perfiles y sesiones. | Vista previa y selección manual. |
| Documentos, Imágenes, Vídeos, Música y Descargas | Encontrar archivos grandes, antiguos o descartables según filtros elegidos por el usuario. La antigüedad o el tamaño por sí solos no indican que un archivo sea prescindible. | Nada preseleccionado; enviar a la papelera tras confirmar. Sin eliminación automática. |
| Papelera | Mostrar cuánto ocupa y permitir revisar y vaciar su contenido. Indicar que vaciarla es permanente. | Confirmación por separado. |
| Cachés de desarrollo | Mostrar artefactos identificados, como `target/` de Rust, solo bajo directorios de proyectos que el usuario elija. | Vista previa y selección manual. |

Cada vista previa debe mostrar qué regla encontró cada grupo, qué elementos están seleccionados y cuánto espacio **se estima** que se recuperará. Los enlaces duros y el almacenamiento compartido pueden hacer que el espacio recuperado sea menor. Enviar archivos a la papelera tampoco equivale a liberar espacio de inmediato.

Si la papelera no está disponible para una ubicación, Cleanit debe informarlo en lugar de convertir la operación en un borrado permanente. Las acciones parciales deben mostrar qué se procesó y qué se omitió, sin obligar a repetir toda la operación.

### Programación

- **Escaneo programado:** permitir elegir qué ubicaciones analizar, cada cuánto y en qué horario. Un escaneo solo genera un resumen; nunca borra archivos.
- **Limpieza automática:** configuración aparte y apagada inicialmente. Solo puede actuar sobre temporales propios contemplados por reglas explícitas, con antigüedad mínima, ubicaciones y exclusiones visibles. Antes de activar una regla, mostrar una simulación.
- Mostrar el próximo horario, último resultado y espacio recuperado. Permitir ejecutar ahora, pausar o desactivar cada regla. Si ya se está ejecutando un trabajo, no iniciar otro.
- Usar unidades y temporizadores de **systemd de usuario** en Omarchy como implementación inicial, sin un demonio de Cleanit ni un cron propio. Documentar el comportamiento cuando no hay sesión disponible; no ejecutar trabajo acumulado de forma sorpresiva al iniciar sesión.
- Mantener un historial local acotado de resultados y fallos. Las notificaciones son optativas y no incluyen nombres de archivos por defecto.

## 3. Interfaz: una extensión de Omarchy

Una sola ventana con tres secciones: **Almacenamiento**, **Limpieza** y **Programación**. Debe verse como una herramienta de Omarchy: tipografía y colores del tema activo, contraste correcto en temas claros y oscuros, bordes coherentes con el escritorio y transiciones breves. Las acciones comunes se manejan con teclado y por puntero; el foco y el estado de selección deben ser visibles. Las barras de almacenamiento incluyen texto y valores, para que el color no sea la única señal.

- **Inicio:** mostrar capacidad y disponibilidad antes de calcular tamaños recursivos. El escaneo no debe bloquear la ventana.
- **Detalles:** mantener el contexto de la unidad o carpeta. Abrir un panel lateral en ventanas amplias y una vista de detalle en ventanas estrechas.
- **Limpieza:** separar con claridad «Analizar», «Revisar selección» y «Limpiar». La confirmación indica cantidad, destino (papelera o eliminación) y estimación de espacio.
- **Estados:** mostrar carga progresiva, cancelación, resultados parciales, fallos y carpetas sin permisos con mensajes concretos. La UI debe responder durante el escaneo; no prometer un porcentaje cuando el total aún no se conoce.

No cambiar archivos de configuración de Omarchy para adaptar la interfaz. Las preferencias de Cleanit son propias e independientes.

## 4. Arquitectura y presupuesto de recursos

**Rust** se encarga de consultar montajes, recorrer el sistema de archivos, aplicar reglas y ejecutar operaciones autorizadas. **Quickshell/QML** presenta resultados, recibe selección y confirmaciones y lanza el binario de forma asíncrona. Los trabajos programados usan el mismo binario sin abrir la interfaz. La UI recibe resultados incrementales en lotes; no lanza un proceso por archivo ni vuelve a calcular totales al dibujar.

Reglas de implementación:

- Consultar primero metadatos baratos de los montajes. No lanzar un recorrido recursivo al iniciar la app, no leer contenido para calcular tamaños y no generar miniaturas durante un escaneo.
- Recorrer solo la ubicación seleccionada. Usar concurrencia acotada y **un trabajo de disco a la vez** por usuario por defecto; aplicar prioridad baja a los trabajos programados. Mantener la cola de resultados acotada y detener el recorrido al cancelar.
- Conservar agregados por carpeta y un conjunto acotado de los elementos más grandes. Paginar o virtualizar listas extensas y enviar cambios agrupados a la UI. No mantener un índice permanente de todo el disco.
- Reutilizar resultados locales con caducidad y un límite de tamaño. No sondear montajes, carpetas ni procesos de forma periódica con la app en reposo. No dejar un proceso propio vivo al cerrar la ventana o al terminar un trabajo programado.

### Objetivos de rendimiento

Objetivos iniciales, **no resultados medidos**. Antes de lanzar, registrar hardware, versión de Omarchy, sistema de archivos, carga y condiciones de caché de cada medición. Para la memoria de la interfaz, medir el incremento de RSS frente a una ventana vacía de Quickshell en el mismo entorno.

| Escenario de referencia | Objetivo |
|---|---|
| Abrir la app con montajes locales y caché caliente | Vista inicial interactiva en menos de 1 s en p95, sin escaneo recursivo. |
| Ventana quieta después de mostrar el resumen | Menos del 1 % de un núcleo como promedio en 60 s y hasta 35 MiB de RSS adicional frente a Quickshell vacío. |
| Escanear 100.000 entradas en SSD local, sin leer contenidos | Hasta 64 MiB de RSS del proceso Rust y sin crecimiento proporcional al total de entradas almacenadas en memoria. |
| Escaneo en curso | Navegación y selección fluidas; p95 de respuesta de la UI por debajo de 100 ms en la prueba, y cancelación observable en menos de 1 s en almacenamiento local que responde. |
| Aplicación cerrada, sin trabajo programado activo | Cero procesos propios de Cleanit y cero sondeo. |

Publicar también tiempo total, CPU y volumen de lectura de disco de los escaneos de referencia para detectar regresiones; no usar solo el tiempo total como indicador.

## 5. Integridad, privacidad y alcance

- Ejecutar con los permisos del usuario, sin `sudo` ni servicios privilegiados. Limitar la primera versión a ubicaciones del usuario y a lectura de metadatos de almacenamiento. El borrado de logs del sistema y la limpieza de paquetes Pacman quedan fuera del alcance inicial.
- No seguir enlaces simbólicos ni cruzar puntos de montaje durante un escaneo por defecto. Revalidar antes de borrar que el archivo sigue siendo el que se revisó y está dentro de la ubicación permitida. Si cambió, no se puede validar o desapareció el volumen, omitirlo e informar.
- No borrar contenido personal por edad, tamaño, extensión o coincidencia de nombre. No borrar configuraciones, archivos de proyectos ni cachés desconocidas de forma automática.
- Mantener el historial local, de tamaño y antigüedad acotados, con opción para borrarlo. No enviar rutas, nombres ni hábitos de uso a ningún servicio externo.

## 6. Orden de implementación y aceptación

1. **Inventario de solo lectura.** Visualizar unidades, particiones y carpetas XDG; navegación y propiedades básicas. Probar unidades sin montar, volúmenes compartidos, ausencia de permisos y tema claro y oscuro.
2. **Análisis a pedido.** Calcular tamaños de forma incremental, mostrar archivos grandes y permitir cancelar. Probar una carpeta de 100.000 entradas, archivos dispersos, enlaces, resultados parciales y los presupuestos de recursos.
3. **Limpieza manual.** Implementar vista previa, selección, papelera para archivos personales y eliminación confirmada de temporales propios. Probar cambios entre análisis y borrado, archivos reemplazados, errores parciales y falta de papelera.
4. **Programación.** Agregar escaneos y limpieza de temporales como reglas separadas. Probar solapamiento, pausa, sesión no disponible y exclusión de datos personales. Verificar que no quede un proceso en reposo.
5. **Ampliaciones según uso.** Cachés de aplicaciones y artefactos de desarrollo, historial y notificaciones. Considerar búsqueda de duplicados como trabajo explícito y de mayor costo; nunca habilitarla de forma periódica por defecto.

La primera versión se considera lista cuando permite identificar qué ocupa espacio, previsualizar y aplicar una limpieza manual de temporales, y demuestra que cumple los límites de recursos y los resguardos de integridad en casos reproducibles.
