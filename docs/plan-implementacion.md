# Cleanit · Plan de implementación

El producto se entregará en cinco fases consecutivas. Las primeras tres completan y prueban el motor Rust desde la terminal, incluso para las funciones que necesitan las últimas pantallas. La cuarta construye la ventana Quickshell, el sistema visual y Almacenamiento. La quinta conecta Limpieza y Programación y verifica el producto completo. Cada fase tiene una condición de salida comprobable antes de iniciar la siguiente.

La especificación define las operaciones permitidas. El HTML proporciona geometría, textos, iconos, temas y estados. El PDF fija el aspecto de cada lámina. Los nombres, fechas, rutas y cantidades de los diseños sirven para pruebas visuales deterministas. En una sesión normal proceden del sistema del usuario. Ver [especificación](especificacion.md), [diseño HTML](<Cleanit — UI para Omarchy.html>), [referencia PDF](<Cleanit — UI para Omarchy.pdf>) y [contexto de implementación](contexto-implementacion.md).

## Fase 1 · Inventario de almacenamiento y contrato del motor

**Dependencia.** Partir del árbol de trabajo actual. Rust 2021 ofrece `status` y `--version`/`-V` sin dependencias. La ventana usa `CLEANIT_BIN` o el `PATH`. Conservar los cambios locales en README, traducciones JS, QML y Rust, el selector Sistema/English/Español y las preferencias XDG. Mantener la UI actual operativa durante las tres fases Rust.

**Tareas**

1. Separar la entrada CLI, la consulta Linux y la representación de respuestas. Conservar los bytes y códigos de salida del contrato existente para scripts, incluida la salida 2 por uso inválido. Agregar comandos distintos para el protocolo de la UI. Mantener los diagnósticos de terminal traducibles en `src/i18n.rs`.
2. Combinar topología de dispositivos y particiones con montajes del proceso, tipos de sistema de archivos y estadísticas de capacidad. Probar primero con datos capturados de sysfs, `mountinfo` y un proveedor de estadísticas inyectable. Representar disco interno, USB, LVM, red, sin montar, solo lectura y montaje desaparecido. Agrupar Btrfs y montajes que comparten capacidad mediante identidad del sistema de archivos. Distinguir capacidad de partición, bytes usados, disponibles para el usuario y desconocidos. Limitar consultas que puedan bloquear al abrir una unidad de red.
3. Resolver las seis carpetas XDG, ubicaciones desactivadas, ausentes y rutas personalizadas. Obtener propiedades baratas y permisos efectivos. Abrir la ubicación mediante argumentos o URI codificados de forma segura. Suscribir eventos de montaje solo con la vista abierta, con actualización manual como respaldo. La apertura y la actualización del inventario leen metadatos sin iniciar recorridos.
4. Acordar el siguiente contrato versionado antes de programar los consumidores. Usar subprocesos asíncronos por operación, JSON para respuestas breves y JSON por línea para eventos extensos. Una operación larga acepta cancelación por identificador y conserva los lotes ya confirmados.

| Familia de operaciones propuesta | Entrada validada por Rust | Salida que necesitará QML |
|---|---|---|
| Inventario, carpetas, refresco y eventos de montaje | Alcance, identidad de unidad o carpeta | Árbol, propiedades, capacidad compartida, disponibilidad, cambio o desconexión |
| Escanear, consultar página y cancelar | Raíz autorizada, filtros, orden, cursor, identificador de trabajo | Inicio, lotes de agregados, contadores, reloj, total conocido opcional, cursor y resultado terminal |
| Previsualizar, revisar, preparar, aplicar y reintentar | Categoría, regla, IDs seleccionados, destino, revisión confirmada | Regla y exclusiones, selección, estimación, capacidades por volumen, recibo y motivos de omisión |
| Administrar tareas, simular, activar, ejecutar, pausar, desactivar y cancelar | ID, versión de regla, calendario, ubicaciones y opciones | Estado, próximo horario, último resultado, trabajo activo, simulación y versión autorizable |
| Historial y preferencias de aviso | Cursor, solicitud de borrado u opción explícita | Resúmenes locales acotados y modo de aviso |

Cada mensaje identifica versión del protocolo, operación y solicitud. Los eventos añaden trabajo y número de secuencia. Identificadores opacos enlazan filas y selecciones. Transportar valores exactos de 64 bits mediante enteros decimales en cadena cuando atraviesen JavaScript. Distinguir cero y desconocido, instantes absolutos y duraciones, valores lógicos, asignados, estimados y efectivamente medidos. Definir representación reversible para nombres Unix de bytes arbitrarios y una etiqueta segura para mostrar. Las órdenes destructivas referencian selecciones que guarda el motor. Definir tamaño máximo de línea/lote, cursores caducados, versión incompatible, errores por código y parámetros, salida abrupta, fin de flujo y un único evento terminal por trabajo completado. Reservar stdout para el protocolo y stderr para diagnóstico.

**Entregables.** CLI de inventario, modelo de identidades y capacidad, documento del protocolo con ejemplos por operación, muestras deterministas y pruebas de compatibilidad para el prototipo.

**Pruebas y salida.** Ejecutar formato, compilación, pruebas unitarias y de CLI. Reproducir los cinco tipos de almacenamiento visibles en 1–2 y las carpetas de 3–4. Cuatro subvolúmenes sobre un mismo sistema cuentan una vez. Una partición desmontada informa uso desconocido. Un montaje lento permite presentar los demás. Cambiar de idioma conserva los identificadores y claves de máquina. Aceptar la fase cuando la ventana existente siga abriendo y el inventario se pueda ejercer íntegramente desde CLI sin recorrer árboles.

## Fase 2 · Análisis incremental y limpieza manual en Rust

**Dependencia.** Identidades, errores y contratos de la fase 1. El mismo motor de análisis debe servir a carpetas, revisión manual y simulaciones programadas.

**Tareas**

1. Recorrer explícitamente la raíz elegida mediante metadatos. Concurrencia, canales, caché y lista de mayores consumidores acotados. Registrar tamaño lógico, bloques asignados, conteos, categorías, antigüedad y motivos de parcialidad. Tratar archivos dispersos, enlaces duros y espacio compartido. Aplicar filtros y orden sobre resultados disponibles, paginar y declarar los límites si la muestra resulta insuficiente. Un nuevo recorrido requiere una petición explícita. Conservar el último cálculo y su fecha con límites de tamaño y caducidad.
2. Compartir entre todos los procesos un bloqueo por usuario para trabajos de disco. Enviar deltas en lotes incluso si el total final es desconocido. Interrumpir el productor al cancelar o perder el volumen y conservar los resultados válidos, incluidos los grupos ya revisables. El inventario barato sigue disponible. Excluir por defecto cruces de montaje, enlaces simbólicos, red y extraíbles. Una inclusión puntual se limita a la raíz elegida y a ese trabajo.
3. Implementar las cinco categorías con reglas identificables y listas paginadas. Para temporales, exigir archivo regular propio, ruta reconocida y antigüedad. Excluir sockets, bloqueos, PID y rutas privadas de servicios. Para cachés regenerables, delimitar directorios concretos por aplicación y explicar el costo de regeneración. Cubrir los grupos de la lámina 5 con muestras de Firefox, Chromium, miniaturas, Spotify, pip, Mesa y fontconfig. Excluir sesiones, cookies, perfiles de datos y configuración. Para documentos personales, selección inicial vacía, filtros y papelera. Para desarrollo, exigir proyecto elegido y evidencia de artefacto generado antes de ofrecer `target/` o `node_modules/`. Para Papelera, inventariar por volumen y confirmar el vaciado permanente por separado.
4. Construir una vista previa estable con IDs, revisión, regla, grupos, número de elementos y bytes estimados. Guardar manifiestos temporales con acceso privado, vida acotada y paginación en disco cuando haga falta. Ligar la confirmación al manifiesto, selección y destino exactos. Al cambiar uno, recalcular la revisión. Separar «enviado a la Papelera», «ocupación en la Papelera» y «recuperado» con su método o incertidumbre.
5. Resolver destinos de papelera por volumen, con su información de restauración. La operación predeterminada ante un destino ausente omite esos elementos. Una eliminación permanente elegida para categorías admisibles requiere una operación y confirmación nuevas. El motor rechaza esa opción para archivos personales. Revalidar identidad, tipo, propietario, montaje, ancestros permitidos y metadatos de cada entrada al aplicar. Usar directorios abiertos y operaciones relativas, evitar enlaces y carreras por sustitución. Si el directorio puede cambiar de forma no controlada y no es posible asegurar qué entrada se procesará, omitir. Evitar borrados recursivos ciegos de carpetas que pudieron recibir archivos.
6. Registrar cada resultado hasta que sea durable. Devolver resumen por causa, lista completa y reintento restringido a los omitidos, sujeto a nueva verificación. Recuperar o informar operaciones interrumpidas sin repetir archivos procesados. Delimitar datos privados en directorios XDG del usuario. La limpieza manual y las pruebas operan sin privilegios. Mantener rutas, nombres, historial y hábitos de uso en el equipo, sin telemetría.

**Entregables.** Escáner, consultas y caché limitada, motor de reglas, inventario de papelera, aplicación confirmada y recibos. Ejemplos CLI para completar Analizar → Revisar selección → Limpiar → Resumen sin interfaz gráfica.

**Pruebas y salida.** En directorios descartables verificar permisos denegados, volumen retirado, enlaces duros/simbólicos, archivos especiales y dispersos, dueño distinto, reemplazo de archivo o de ancestro, remonte, archivo desaparecido, falta de papelera, selección caducada y reintento tras interrupción. Comprobar integridad del contenido protegido antes y después. En SSD local con 100.000 entradas, RSS Rust ≤64 MiB, cancelación observable en <1 s en almacenamiento que responde. Guardar tiempo, CPU y bytes leídos. Salida cuando el CLI reproduzca las operaciones de 3–10 y las causas de 14, con totales verificables y un solo recorrido activo.

## Fase 3 · Programación en Rust y cierre funcional del motor

**Dependencia.** Bloqueo común, reglas, simulaciones, ejecución y recibos de la fase 2. Esta fase cierra las funciones Rust antes de crear pantallas QML.

**Tareas**

1. Incorporar creación y edición de escaneos y reglas con alcance, frecuencia, hora local y zona. Un escaneo guarda únicamente un resumen. La limpieza automática empieza apagada y acepta solo temporales propios identificados por reglas, antigüedad, ubicaciones y exclusiones explícitas. Rechazar configuraciones que intenten automatizar personales, cachés o proyectos aun si llegan directamente al CLI.
2. Simular cada regla antes de activarla. Mostrar fecha, frecuencia, ubicaciones, exclusiones, muestra paginada, número de candidatos y estimación. La activación valida la revisión simulada. Modificar una condición invalida la simulación anterior. Al ejecutarse, volver a evaluar el estado actual con los mismos resguardos de la limpieza manual.
3. Gestionar unidades y temporizadores de systemd **de usuario** propiedad de Cleanit, con activación explícita, baja prioridad y sin recuperación de horarios perdidos al inicio de sesión. Exponer crear, consultar, editar, pausar, reanudar, ejecutar ahora, cancelar y desactivar. Coordinar cambios de archivo y recarga de unidades, escribir de forma atómica y dejar un estado reparable si falla el gestor. Usar argumentos estructurados e identificadores de unidad seguros. No incorporar rutas arbitrarias en órdenes de shell.
4. Mostrar trabajo en curso, progreso, siguiente ejecución, último resultado y recuperado o detectado según el tipo de tarea. En la sesión activa, serializar solicitudes y evitar duplicados de la misma tarea. Acotar la espera y descartar la cola de la sesión al cerrarla. Validar sesión incluso si el gestor systemd del usuario permanece activo tras cerrar sesión. Exponer el estado mediante consultas y eventos finitos. Mientras hay trabajo, un proceso del trabajo puede publicar el progreso. El último trabajo termina sin dejar un agente residente.
5. Mantener historial local acotado por edad, cantidad y tamaño. La referencia muestra las últimas 30 entradas. Permitir consultar y borrar el historial. Implementar avisos optativos, con solo totales por defecto y control separado para permitir nombres. Guardar los detalles locales con permisos del usuario. Traducir los diagnósticos humanos y conservar códigos estables para JS.

**Entregables.** CLI de tareas y simulaciones, unidades de usuario administrables, estado y eventos de ejecución, historial y avisos, y ejemplos versionados del contrato completo. Publicar la matriz que vincula cada control de las láminas 1–14 a una respuesta real, incluidos los datos para los ocho estados de la lámina 14.

**Pruebas y salida.** En un gestor de usuario de prueba, simular y activar una regla, pausarla, cambiar su horario, ejecutarla y desactivarla. Probar sesión ausente, gestor no disponible, fallo al escribir unidades, cambio de hora, dos clientes simultáneos, mismo horario, cierre de sesión con cola, historial vacío/rotado y aviso sin rutas. Ejecutar los flujos de las fases 1–3 solo con el binario de producción. La barrera para empezar QML exige operaciones y errores demostrables para cada control, privacidad por defecto, cero solapamientos y cero procesos de Cleanit al cerrar sin trabajo. Adjuntar resultados de contrato, seguridad, integración y recursos.

## Fase 4 · Sistema visual QML, navegación y Almacenamiento

**Dependencia.** La barrera Rust de la fase 3 debe estar aprobada. Usar los lotes, resultados y códigos reales del motor. Reservar muestras deterministas para pruebas.

**Tareas**

1. Construir `Theme.qml` con un adaptador de solo lectura del tema activo, tipografía monoespaciada y radio del escritorio. Implementar los 14 colores semánticos de la lámina 15 y los fondos de aviso del HTML. La referencia usa JetBrains Mono, métrica 22/700, título 17/700, sección 15/700, cuerpo 13/400, leyenda 12/400 y etiqueta 11/500. Espaciado 4/8/12/16/20/24 px, divisor 1 px, borde activo y foco 2 px, controles 32–40 px, filas 40–48 px y transiciones 120 ms. Aplicar los valores específicos de cada componente del HTML cuando difieran de esta escala general.
2. Implementar ventana única, navegación 1/2/3, indicador del trabajo, foco, selección, puntero, Tab/Shift+Tab, Enter/Espacio, F5 y Esc según el contexto. Distinguir foco y selección cuando coexisten. Construir controles, filas, barras con valor textual, indicadores indeterminados, diálogos, banners, listas y acciones reutilizables. Recrear los trazos y dimensiones de los iconos de referencia. Adoptar una ubicación accesible para Idioma que preserve el encuadre de las láminas.
3. Conectar el transporte con lectura incremental, límite de lote, descarte de eventos obsoletos y liberación de suscripciones al salir. Mostrar mensajes traducidos por código y mantener la selección al recibir un lote. La UI presenta los agregados de Rust. Usar modelos paginados y delegados virtualizados. Mantener `preferences.ini` compatible y cambio inmediato de idioma y tema.
4. Construir Almacenamiento con barra de 52 px y panel de detalle de 420 px en el lienzo ancho. Implementar F5, discos y asignaciones, rutas compartidas, tipo de conexión, etiquetas y estados de capacidad. Ofrecer las seis carpetas XDG y el selector libre. El detalle de carpeta muestra propiedades, último cálculo, análisis explícito, lista de consumidores, filtros, orden y apertura de ubicación. En el lienzo de 480 px aplicar cabecera de 44 px, navegación de 40 px y detalle con Volver/Esc. Restaurar foco y posición al volver y mantener la selección al redimensionar.
5. Implementar estados de carga, permisos, cancelación, desconexión, motor inaccesible, filtros vacíos y red excluida con las acciones de la lámina 14. Probar el catálogo visual de tokens y estados interactivos en un escenario QML de prueba. Las láminas 14 y 15 son referencias transversales y se verifican sin crear secciones adicionales del producto.

**Entregables.** Ventana navegable, adaptador Rust/QML, tema, componentes y Almacenamiento completo. Capturas de 1–4 y 15 y del subconjunto correspondiente de 14. Catálogos EN/ES con las claves nuevas y nombres accesibles.

**Pruebas y salida.** Verificar las barras de uso normal, de advertencia a partir de 85 %, de red excluida y de uso desconocido, texto de uso en ambas apariencias, contraste y teclado. Probar montaje durante la sesión, desconexión durante análisis, filtros sin nuevo recorrido, reingreso con caché y cambio ancho/estrecho sin perder contexto. Al abrir con caché caliente, p95 interactivo <1 s. En reposo durante 60 s, CPU media <1 % de un núcleo y RSS adicional ≤35 MiB frente a Quickshell vacío en el mismo entorno. Las capturas de la fase deben pasar el protocolo de comparación indicado abajo.

## Fase 5 · Limpieza, Programación y aceptación integral

**Dependencia.** Contrato funcional completo de las fases 1–3 y componentes, navegación y tema verificados en la fase 4.

**Tareas**

1. Construir Limpieza con pasos Analizar, Revisar selección y Limpiar. Reproducir el panel de categorías de 290 px, la vista previa lateral de 330 px, la selección individual y grupal, seleccionar todo/ninguno, tabla de reglas y exclusiones, paginación y pie con estimación. Conectar los cinco tipos de limpieza. Durante un análisis, mostrar contadores, grupo que crece, resultados disponibles, tiempo y Cancelar/Esc. Conservar selección y lote parcial. Para un total desconocido usar progreso indeterminado.
2. Reproducir las dos confirmaciones de 560 px, con fondo atenuado, foco contenido y retorno de foco. Mostrar cantidades, grupos, destinos, disponibilidad de papelera por volumen, estimación e impacto inmediato. El botón nombra la acción y la cantidad. Mostrar resumen completo, cancelado o parcial, con causas, reintento de omitidos, lista, Abrir Papelera y Hecho. Conectar vaciado permanente con confirmación independiente.
3. Construir Programación con trabajo activo/cancelación, tablas separadas de escaneos y reglas, acciones de fila, historial lateral de 380 px, limpieza de historial y preferencias de notificación. Implementar los formularios invocados por Nuevo escaneo, Nueva regla y Ajustar regla usando el mismo lenguaje visual. Reproducir el diálogo de simulación de 640 px con métricas, exclusiones, muestra paginada y acciones Cancelar, Ajustar regla y Activar regla. Activar depende de la revisión simulada.
4. Completar los ocho estados de 14 en su contexto real. Para permisos, listar las carpetas omitidas y abrir ubicación. Tras cancelar, permitir revisar lo encontrado o reanalizar. Ante desconexión, ofrecer actualizar unidades y descartar el aviso. Ante fallo del motor, reintentar y copiar detalles. En los cuatro estados restantes, permitir crear el primer escaneo, quitar/editar filtros, volver desde la papelera vacía e incluir la red solo esta vez, respectivamente. Validar español e inglés para cada pantalla, variantes regionales, fallback a inglés, singular/plural, fechas y unidades locales, nombres largos y errores. Preservar prioridad `CLEANIT_LANG`, `LC_ALL`, `LC_MESSAGES`, `LANG` y preferencia explícita de ventana. Verificar claves y parámetros de ambos catálogos, incluido cambio de idioma con un diálogo abierto.
5. Ejecutar el flujo real completo con árboles y tareas descartables. Medir durante escaneo el p95 de respuesta a navegación/selección (<100 ms), cancelación (<1 s), tiempo total, CPU, lectura y RSS. Repetir apertura, reposo y cierre de las fases anteriores. Registrar hardware, almacenamiento, carga, caché, versiones de Omarchy, Quickshell, Qt y Rust, escala y tipografía. Verificar ausencia de procesos propios y sondeo después del cierre sin trabajo programado activo.

**Entregables.** Las tres secciones funcionales, galería de comparación por lámina, resultados de pruebas con el motor real y registro de diferencias, decisiones y mediciones. Actualizar la documentación de uso, límites y programación para que describa el producto entregado.

**Pruebas y salida.** Cubrir con teclado y puntero el recorrido de cada acción, incluyendo cancelar antes de confirmar, reintentar solo omitidos y activar una regla tras simulación. Ningún control visible de producción devuelve datos de muestra. Exigir aprobación funcional, de integridad, visual y de recursos. Una medición ausente o una divergencia sin resolver deja abierto su criterio.

### Matriz de trazabilidad visual y funcional

| Lámina | Escenario para la captura y la prueba | Motor | UI |
|---|---|---|---|
| 1 | Almacenamiento oscuro, Btrfs seleccionado, cuatro rutas compartidas, cinco dispositivos/asignaciones, accesos XDG, F5 | 1 | 4 |
| 2 | Misma selección y geometría en tema claro, legibilidad de solo lectura, sin montar y red | 1 | 4 |
| 3 | Descargas analizada, tamaños lógico/asignado, fecha, conteos, filtros, orden y acciones por consumidor | 1–2 | 4 |
| 4 | Detalle estrecho, botones Volver/Esc, navegación secundaria, métricas y lista desplazable | 1–2 | 4 |
| 5 | Revisión oscura, siete grupos de caché, selección parcial y panel del grupo Firefox | 2 | 5 |
| 6 | Misma revisión clara, tabla, selección visible y pie con estimación | 2 | 5 |
| 7 | Análisis activo, contadores, lote listo/grupo creciendo, tiempo y cancelación | 2 | 5 |
| 8 | Confirmación, papelera recomendada, estimación e impacto inmediato, alternativa según categoría | 2 | 5 |
| 9 | Papelera ausente en un volumen, 312 omitibles en la muestra y destino seguro predeterminado | 2 | 5 |
| 10 | Resultado parcial, enviados, ocupación y omitidos por causa, acciones sobre los omitidos | 2 | 5 |
| 11 | Programación oscura, trabajo en curso, escaneo semanal, regla activa y desactivada, historial/avisos | 3 | 5 |
| 12 | Mismos estados en tema claro, acciones ejecutar/pausar y notificaciones | 3 | 5 |
| 13 | Simulación, versión de regla, ubicación, antigüedad, exclusiones, periodicidad y confirmación | 2–3 | 5 |
| 14 | Permiso denegado, cancelado, desconectado, motor inaccesible, sin tareas, sin coincidencias, papelera vacía y red excluida | 1–3 | 4–5 |
| 15 | Muestra del sistema visual, interacciones normal/hover/foco/seleccionado/deshabilitado, barras y progreso | Datos controlados | 4–5 |

### Protocolo de aceptación visual

- Extraer las quince plantillas del manifiesto del HTML en el orden de páginas y registrar sus propiedades y dimensiones. Contrastar con el PDF rasterizado a 96 ppp. Capturar el área cliente de QML a 1× con idénticos datos, estado, idioma español, reloj, fuente, paleta, dimensiones y animaciones estabilizadas. El lienzo habitual es 1280 × 800 px, el 4 es 480 × 860 px y el 15 es 1440 × 1100 px. Usar un catálogo de prueba para componer las muestras 14 y 15 y guardar también evidencia de sus componentes en la aplicación.
- Comparar lado a lado y por superposición. Como umbrales de aceptación propuestos, permitir ≤2 px lógicos de diferencia en posición y tamaño de cabecera, paneles, filas, controles, diálogos y líneas base principales. Exigir colores de relleno y grosores de borde exactos en muestras interiores de referencia, el mismo orden, saltos de línea y número de filas visibles, y ningún control perdido, recortado o superpuesto por la traducción. En tipografía permitir diferencias de rasterizado de bordes entre Qt y el navegador.
- Guardar por lámina referencia, captura QML, mapa de diferencias y mediciones por componente. Objetivo adicional propuesto para regiones estáticas comparables: ≥99 % de píxeles con diferencia máxima de canal RGB ≤8, excluyendo únicamente contornos de glifos antialias de 1 px identificados y documentados. Comparar textos, iconos, controles y su geometría también de forma individual. Registrar cualquier diferencia de rasterizado con su causa. No ampliar máscaras para ocultar cambios de layout.
- Repetir en EN, tema activo claro/oscuro, escalado fraccional, anchos intermedios y después de cambiar de idioma o tamaño. Para variantes sin lámina, usar como criterios ausencia de solapamientos, acciones alcanzables, foco visible de 2 px y texto legible en cada estado. Comprobar en las dos paletas de referencia el contraste ≥4,8:1 del texto atenuado sobre selección según la lámina 15. Presentar totales de comparaciones aprobadas sobre 15 y mantener la evidencia de cualquier excepción de producto expresamente aceptada.

### Decisiones a cerrar durante la ejecución

| Decisión | Propuesta operativa y punto de resolución |
|---|---|
| Borrado permanente de cachés en 8–9 | Mantener la alternativa para una categoría validada mediante una nueva confirmación con destino explícito. Si producto restringe más la eliminación, documentar la divergencia visual en esa rama. Los personales van a la papelera o quedan omitidos. Cerrar permisos por categoría en fase 2. |
| Cola y sesiones | Permitir espera acotada únicamente en sesión activa. Definir duración, deduplicación y estado visible al vencer. Simular inicio de sesión posterior con trabajo pendiente y verificar que no se ejecute. Cerrar en fase 3. |
| Conservación de datos | Fijar límites de edad y bytes de caché, manifiestos, recibos e historial con mediciones de 100.000 entradas. Usar 30 resultados como ventana visible de referencia. Cerrar límites de análisis en fase 2 y de historial en fase 3. |
| Preferencias y tamaño intermedio | El prototipo incluye selector de idioma y los diseños omiten su emplazamiento. Proponer acción de preferencias accesible desde la marca y por teclado, con selector persistente. Derivar el cambio a detalle estrecho del espacio real para textos y controles en EN/ES. Validar con capturas en fase 4. |
| Discrepancias de muestra, tipografía y fidelidad | Para las capturas fijar los datos y textos ilustrativos del original aunque alguna fecha y algún filtro del dibujo no concuerden. Probar por separado con datos coherentes el filtrado y los totales reales. Usar JetBrains Mono y paleta de referencia para el cotejo, respetar fuente y paleta activas en producción. Acordar en fase 4 el entorno gráfico de comparación y los umbrales propuestos. |
| Alcance anunciado por el README | Alinear README con la especificación antes de cerrar fase 5. La entrega contempla almacenamiento, carpetas, cinco categorías, programación, historial y avisos. Pacman, logs privilegiados y detección de duplicados quedan como propuestas futuras, fuera de los controles de estas láminas. |
