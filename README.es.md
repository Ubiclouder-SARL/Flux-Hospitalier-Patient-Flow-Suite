# Flux Hospitalier — Patient Flow Suite

Suite de flujo de pacientes **no clínica** para hospitales: camas, comidas, transportes, servicios,
higiene, material, visitas y plan de emergencias. Un solo ejecutable en el servidor del servicio,
con interfaz en tiempo real en el puesto, el teléfono y el mural de la planta.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![telemetría](https://img.shields.io/badge/telemetr%C3%ADa-ninguna-green)

**Idiomas** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Cockpit de camas](docs/images/cockpit-lits.jpg)

- **Centro piloto:** CH Val-de-Marne.
- **Licencia:** EUPL-1.2 — [LICENSE](LICENSE).
- **Vulnerabilidad de seguridad:** [SECURITY.md](SECURITY.md), no abrir un issue público.
- **Idiomas de la interfaz:** fr · en · de · es · it · nl · pl.

## Lo que cubre el producto y lo que no

| En el ámbito | Fuera del ámbito |
|---|---|
| Identidad administrativa, habitación, cama, traslados | Antecedentes, alergias, constantes, medicamentos |
| Pedidos, trasvases, entregas, plan de emergencias | Prescripción, dosificación |
| Comidas, transportes, higiene, material, visitas, servicios | Imagen clínica, informes |

Sin diagnóstico, sin tratamiento, sin datos clínicos.

## Módulos

| Módulo | Pantallas |
|---|---|
| **Camas** | Cockpit en tiempo real, admisión, solicitudes de cama, negociación entre servicios, reservas, historial, diario |
| **Comidas** | Pedidos, cocina, menús |
| **Transportes** | Cola de espera, planificación, flota |
| **Servicios** | Citas, planificación semanal, proveedores, alquiler, catálogo |
| **Higiene** | Tablero de limpieza, rondas |
| **Material** | Órdenes, registro, planes |
| **Visitas** | Sala de recepción, horarios de visita |
| **Plan de emergencias** | Activación, capacidad de crisis, llamamientos, triage, supervisión, fichas dinámicas, contraste, conciliación, diario, levantamiento |

Los ocho módulos están en el ejecutable, sin opción de pago. Lo que ve un usuario depende de su
rol y de sus unidades, no de una licencia.

## Inicio rápido

Sin instalación: el ejecutable y sus datos caben en una carpeta, y la carpeta se puede mover.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Interfaz: **https://localhost:8443** — acceso `demo-admin` / `admin-libre-2026`, **cámbielo de
inmediato**.

- `seed` inserta la configuración incluida en el producto (unidades, franjas de edad, reglas,
  cuentas de demostración). `seed --demo` añade además pacientes, estancias y movimientos ficticios,
  para una demo o una prueba.
- `serve` aplica las migraciones al arrancar: `migrate` solo hace falta una vez.
- `--embedded` arranca el PostgreSQL integrado (se crea en la primera ejecución). Sin esa opción, la
  aplicación se conecta a la base indicada en `pm.toml` o `PM_DATABASE_URL`.
- Para empezar de cero: `seed --force` (borra los datos existentes).

Base de datos de desarrollo (pruebas, contribución): `docker compose up -d` aporta PostgreSQL 16 en
el puerto **5433**, conforme a la URL por defecto
`postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Comandos

| Comando | Efecto |
|---|---|
| `migrate` | crea o actualiza el esquema |
| `seed` | inserta la configuración incluida — `--demo`: pacientes ficticios, `--force`: borra antes, `--no-demo-accounts`: desactiva las cuentas `demo-*` |
| `serve` | arranca el servidor (HTTPS por defecto, migraciones automáticas) |
| `serve --embedded` | usa el clúster PostgreSQL integrado |
| `serve --http` | HTTP simple — solo en una red de confianza |
| `serve --host <nombre\|IP>` | añade un nombre o una IP al certificado TLS (repetible) |
| `serve --no-migrate` | arrancar sin aplicar las migraciones |
| `backup -o <archivo>` | guarda la base de datos en un archivo |
| `restore -i <archivo> [--yes]` | restaura una copia de seguridad |
| `db init \| start \| stop \| status \| url` | gestiona el clúster integrado |
| `ca show` | muestra el certificado de la autoridad interna |
| `ca trust-script [-o <archivo>]` | escribe el script de Windows que instala esa autoridad en el almacén de confianza |
| `update check \| apply` | actualiza desde un binario depositado en la carpeta `update/` |
| `version` | muestra la versión |

El certificado y la autoridad interna se generan en el primer `serve`. Para que los puestos clientes
no muestren avisos: ejecute `ca trust-script` y luego el script generado en cada puesto.
`--host` hace falta cuando el servidor se alcanza por un nombre o una IP distinta de `localhost`,
`127.0.0.1` o `::1`, que siempre están cubiertos por el certificado.

## Configuración

Archivo `pm.toml` situado **junto al ejecutable**, una clave por línea. Precedencia: variables de
entorno, luego `pm.toml`, luego los valores por defecto.

| Clave | Valor por defecto | Función |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | base de datos PostgreSQL |
| `bind_addr` | `0.0.0.0:8443` | dirección y puerto de escucha |
| `data_dir` | carpeta del ejecutable | datos, copias de seguridad, certificados |
| `tls` | `true` | HTTPS con la autoridad interna |
| `session_ttl_hours` | `12` | duración de una sesión |
| `max_failed_logins` | `8` | intentos fallidos antes de bloquear una cuenta |
| `lockout_minutes` | `15` | duración del bloqueo |
| `max_failed_logins_per_ip` | `30` | intentos fallidos tolerados por dirección IP antes de limitar |
| `login_throttle_minutes` | `5` | ventana de conteo de intentos por IP |
| `request_sla_minutes` | `45` | plazo de respuesta de un servicio antes de escalar una solicitud de cama |
| `pg_port` | `15433` | puerto del clúster integrado (solo bucle local) |
| `pg_bin_dir` | junto al ejecutable, luego `PATH` | dónde están `initdb`, `pg_dump`, `psql` |
| `gtm_id` | *(vacío)* | identificador de contenedor de Google Tag Manager. Vacío = no se carga nada de terceros |

Variables de entorno: `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Elementos creados junto al ejecutable: `postgres/` (clúster integrado), `backups/`, `db_password`
(contraseña del clúster integrado, trátela como un secreto), `logs/` y `update/` para una
actualización fuera de línea. Las fotos importadas se limitan a 4 por ficha y 5 MB por envío, y se
redimensionan.

## Cuentas, roles y permisos

Una cuenta tiene **un rol global**, **un rol por módulo** y **una lista de unidades**. Una lista de
unidades vacía significa todo el hospital; si no, el usuario solo ve sus unidades y a los pacientes
atendidos en ellas.

| Rol | Permiso |
|---|---|
| `viewer` | consulta dentro de su ámbito |
| `unit_coordinator` | asigna camas, hace pedidos, gestiona sus unidades; lo demás debe solicitarlo |
| `bed_manager` | ve y arbitra todo el hospital, aprueba las excepciones |
| `admin` | consola de administración, cuentas, estructura, reglas, importaciones |

**Exportación CSV:** es un permiso aparte, **desactivado por defecto**, que se concede usuario por
usuario en Administración → Usuarios (columna «Exportación permitida»). Los administradores lo
tienen y su casilla no se puede modificar. Una exportación nunca devuelve más filas de las que el
usuario ve en pantalla.

**Búsqueda fuera del ámbito:** un coordinador solo lista los pacientes de sus unidades. Encontrar a
otra persona — una admisión, un transporte que llega de otro sitio — pasa por la búsqueda, que
**exige un término y queda registrada** (`patient.search`, con el término y el número de resultados).

## Consola de administración

Administración (solo administradores): **Marca**, **Reglas**, **Estructura** (polos, unidades,
habitaciones, camas, especialidades), **Franjas de edad**, **Compatibilidad de perfiles**,
**Usuarios**, **Motivos de bloqueo**, **Tipos de habitación**, **Perfiles de servicio**, **Datos**
(conjuntos exportables e importables, según la cuenta) y **Diario de auditoría**.

El motor de asignación nunca coloca a nadie: clasifica todas las camas y explica cada bloqueo, con
la autoridad necesaria para levantarlo. Los motivos de bloqueo, los tipos de habitación y los
perfiles de servicio se ajustan en esta consola.

Importaciones admitidas: solo datos maestros y pacientes. Las estancias, las limpiezas y los pedidos
no se pueden importar: son la traza de lo que ocurrió.

## Pantallas y acceso

- **Mural de la planta:** `scripts\kiosk.ps1` abre el tablero a pantalla completa, sin barras ni
  pestañas, con el navegador ya instalado (Edge o Chrome). No requiere instalación.
- **Puesto y teléfono:** el sitio se instala como PWA (Chrome, Edge, Safari).
- **Servidor de visualización dedicado** (`apps/desktop`, Tauri 2): opcional, ver
  [apps/desktop/README.md](apps/desktop/README.md).
  El paso imprescindible antes de instalar un `.exe` en un puesto:
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, de lo contrario
  Smart App Control bloquea el archivo.

## Seguridad en la explotación

- HTTPS con autoridad interna desde el primer arranque; `--http` reservado expresamente a una red de
  confianza.
- Cabeceras de seguridad y Content-Security-Policy estricta en todas las respuestas.
- Sesión en una cookie `httpOnly`; el token de WebSocket es de un solo uso.
- Bloqueo de cuentas y limitación por dirección IP, configurables en `pm.toml`.
- La exportación exige un permiso explícito y se limita al ámbito de unidades del solicitante.
- Diarios de auditoría consultables en la consola; telemetría por defecto: **ninguna**.

El detalle de los controles, del endurecimiento y de lo que no se considera una vulnerabilidad está
en [SECURITY.md](SECURITY.md).

## Despliegue en producción (Coolify)

La imagen de producción se construye con `docker/Dockerfile.prod` (bundle de UI + binario Rust
en una imagen `debian-slim`) y se despliega con `docker-compose.coolify.yml`: dos servicios, la
aplicación y PostgreSQL. Coolify termina TLS y enruta su dominio al servicio `app` en el puerto
8443; la aplicación misma responde en HTTP simple (`serve --http`).

1. En Coolify: nuevo proyecto → tipo de recurso *Docker Compose* → este repositorio, archivo
   `docker-compose.coolify.yml`.
2. Configure en el entorno de Coolify: `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (origen público,
   p. ej. `https://demo.example.com`) y luego el relay SMTP: `SMTP_HOST`, `SMTP_PORT` (`465` =
   TLS implícito, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS` y `LEAD_TO_EMAIL` (buzón del
   equipo, por defecto `info@ubiclouder.com`).
3. Despliegue. La aplicación migra la base de datos al iniciar y muestra las cuentas de
   demostración (`demo-*`) hasta que se activa el modo producción.

### Paso a producción (irreversible)

El interruptor demostración → producción es un comando explícito, y es definitivo:

    docker compose exec app flux-hospitalier promote --production

Borra los datos y las cuentas de demostración, elimina todas las bases de demos alojadas
(`demo_*`), crea el administrador seguro definido por `PM_ADMIN_USERNAME` /
`PM_ADMIN_PASSWORD` (mínimo 12 caracteres) y escribe el marcador de producción. A partir de
ahí, nada reactiva la recolección de prospectos ni las cuentas de demostración.

## Documentación

- [SECURITY.md](SECURITY.md) — reportar una falla, endurecimiento de la explotación, versiones
  admitidas.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — controles aplicados en
  la última revisión de seguridad y puntos que quedan por vigilar.
- [apps/desktop/README.md](apps/desktop/README.md) — construir y desplegar el servidor de
  visualización.
- [CONTRIBUTING.md](CONTRIBUTING.md) — solo si modifica el código.
