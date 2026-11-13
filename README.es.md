# Flux Hospitalier — Patient Flow Suite

**En la mayoría de los servicios, la cama se decide por teléfono, en una hoja de
cálculo compartida y bloqueada por quien la abrió, y por la persona que ya lo
sabe.**
Flux Hospitalier responde en su lugar — *dónde está la cama, quién puede
ocuparla, quién tiene que liberarla* — en tiempo real, en el muro TV del servicio
como en el teléfono de la coordinadora.

*Suite de gestión logística no clínica para hospitales: camas, comidas,
transportes, servicios, higiene, equipamiento, visitas y plan blanc — un solo
binario en el servidor del servicio.*

![licencia EUPL-1.2](https://img.shields.io/badge/licencia-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![dependencias](https://img.shields.io/badge/dependencias-100%25%20permisivas-green)
![telemetría](https://img.shields.io/badge/telemetr%C3%ADa-ninguna-green)
![módulos](https://img.shields.io/badge/m%C3%B3dulos-8-lightgrey)

![Panel de control de camas — 129 camas, 95 libres, 24 ocupadas, una por habitación y por cama](docs/images/cockpit-lits.jpg)

---

**Idiomas** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · **Español** · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

**Índice** — [Qué sustituye](#qué-sustituye) ·
[El contrato de producto](#el-contrato-de-producto) ·
[La frontera](#la-frontera-es-una-ventaja-no-una-restricción) ·
[Módulos](#los-ocho-módulos) ·
[Cifras](#lo-que-se-verifica-en-lugar-de-prometerse) ·
[Inicio rápido](#inicio-rápido) · [Licencia](#licencia)

## Qué sustituye

| El servicio, esta mañana | Con Flux Hospitalier |
|---|---|
| Una hoja de cálculo de camas compartida, bloqueada por quien la abrió | Un estado de camas **calculado**, nunca guardado dos veces |
| «¿Sabes si se libera una cama?» por teléfono | El muro TV que lo dice, la aplicación que lo justifica |
| Las bandejas contadas a mano antes del almuerzo | El conteo en bandejas, por unidad y por comida |
| La habitación «liberada» porque alguien lo decidió | La liberación a cargo de **un inspector identificado por su nombre**, con marca de tiempo |
| Un plan blanc improvisado en un pasillo (el plan de emergencia por sobrecapacidad) | Un evento **declarado, reversible y registrado** |

## El contrato de producto

**Copiar una carpeta / un ejecutable al servidor del servicio, y funciona** —
sea cual sea el número de módulos activados. Un solo binario, con la UI embebida
dentro (`rust-embed`), una base PostgreSQL.

Sin agentes que instalar en los puestos de trabajo. Sin SaaS. Sin dependencia de
ningún servicio externo: el muro TV del servicio y el teléfono de la coordinadora
hablan con el mismo servidor, y un corte de Internet no cambia nada el estado de
las camas.

## La frontera es una ventaja, no una restricción

Flux Hospitalier **no puede** convertirse en una historia clínica. Ningún
diagnóstico, ningún cuidado, ningún signo vital. La especialidad del servicio es el
único campo que toca los cuidados, y sirve para ordenar los flujos, no para
tratar.

Lo que esa frontera compra — y que ningún módulo del sistema de información
hospitalaria compra:

- **Sin proyecto de urbanización del sistema de información.** El producto no
  toca la historia clínica: no choca ni con el comité de arquitectura, ni con la
  refundación de la historia clínica informatizada, ni con los dieciocho meses de
  aceptación de un módulo hospitalario.
- **Sin datos de salud que alojar.** Lo que circula es logístico: una cama, una
  comida, una franja horaria, un derecho de entrada.
- **Desplegable por el servicio, no por el departamento de TI.** Un binario, una
  base, una tarde.

La sostiene el producto, no la buena voluntad de quien lo opera:

| Dentro del perímetro | Fuera del perímetro |
|---|---|
| Qué cama está libre, reservada, en limpieza, bloqueada | Qué tiene el paciente |
| Quién duerme en qué habitación, con qué acompañante | Constantes, tratamientos, prescripciones |
| Cuántas bandejas a qué hora | Dieta clínica (la dieta es una opción de menú, no un diagnóstico) |
| Quién tiene derecho a entrar, quién está en el edificio | Antecedentes |
| Qué cama abrir durante una crisis de capacidad | Decisión clínica de derivar pacientes |
| Qué especialidad está asignada a qué unidad | Facturación, GHM/DRG |

**No se implementarán:** facturación clínica, farmacia, imagenología, nóminas y
recursos humanos, CSSD, mantenimiento biomédico. Un campo logístico que se
convierte en historia clínica es un bug, no una funcionalidad.

## Los ocho módulos

| Módulo | Qué responde |
|---|---|
| **Camas** | Quién está dónde, qué cama está libre, reservada, en limpieza, bloqueada |
| **Comidas** | Pedidos por paciente y por comida, conteo en bandejas para la cocina |
| **Transportes** | Cola de solicitudes, asignación a vehículos, franjas horarias |
| **Servicios** | Proveedores externos (peluquería, capellanía…), citas, alquiler y préstamo |
| **Higiene** | Rondas de cambio de habitación, lista de verificación, liberación por un inspector identificado por su nombre |
| **Equipamiento** | Registro de equipos, órdenes de trabajo, planes de mantenimiento |
| **Visitas** | Quién tiene derecho a entrar ahora, quién está en el edificio |
| **Plan Blanc** (plan de emergencia por sobrecapacidad) | Activación y levantamiento de la sobrecapacidad, recordatorios nominales, registro |

**La capacidad no es un módulo**: la previsión es una vista sobre Camas. El Plan
Blanc, sí — es un **evento**, con sus tablas, su duración y su reversibilidad.

![Muro TV del servicio — «Pantallas de servicio», una casilla por cama, reservada en azul, ocupada en rojo, libre en verde](docs/images/mur-tv-lits.jpg)

Tres patrones transversales están implementados **una sola vez** y los consumen
varios módulos: **Candado** (bloquear una cama), **Ronda** (una pasada, un agente,
una marca de tiempo), **Acompañante** (quién duerme con quién).

Jerarquía: `Hospital → Edificio → División → Unidad → Habitación → Cama`. Las
habitaciones son simples, dobles o open space. Las pantallas se adaptan al desktop,
a la tablet y al teléfono.

![Comidas — pedidos del servicio, una elección por paciente, conteo en bandejas](docs/images/repas-commandes.jpg)

## Lo que se verifica en lugar de prometerse

| Lo que se mide | Valor |
|---|---|
| Módulos entregados, no anunciados | **8** |
| Tests automatizados — `cargo test --workspace` | **150** |
| Conjuntos de datos exportables, perímetro controlado fila por fila | **33** |
| Locales de la interfaz auditadas por script, no a ojo | **7** (fr / en / de / es / it / nl / pl) |
| Crates de Rust, verificadas licencia por licencia | **253**, 100 % permisivas |
| Binarios que hay que copiar al servidor del servicio | **1** |

## Inicio rápido

```bash
# Base de datos de desarrollo
docker compose up -d          # Postgres 16 en el puerto 5433

# Frontend (construirlo ANTES que el backend — la UI va embebida en el binario)
cd apps/ui && npm ci && npx vite build && cd ../..

# Backend
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Esquema + conjunto de datos de demostración
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier" \
  migrate && \
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier" \
  seed --demo --force
```

Después **`https://localhost:8443`** (TLS autofirmado por defecto — aceptar el
certificado local) — `admin` / `admin-libre-2026`. El conjunto de datos de
demostración llena el hospital de 129 camas y pacientes ficticios: las capturas de
arriba salen de ahí, nada está simulado para la galería.

> ⚠️ **`--demo` crea 14 cuentas con contraseña conocida. Reservado al
> desarrollo.** El propio ejecutable las imprime al crearlas. Nunca desplegar una
> base sembrada en demo en un hospital. Ver `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` cambia la ruta de salida:
`target/x86_64-unknown-linux-gnu/debug/flux-hospitalier`, **no**
`target/debug/flux-hospitalier`. Ejecutar el segundo ejecuta un binario obsoleto.

## Organización

```
crates/pm-core      dominio: camas, habitaciones, unidades, RBAC, patrones transversales
crates/pm-server    API HTTP + WebSocket, un router por módulo
apps/ui             SPA React en siete idiomas (fr / en / de / es / it / nl / pl)
apps/desktop        shell Tauri (en curso)
docker/             imagen de build, scripts de smoke
scripts/            build / package / kiosk / harness del lado de Windows
docs/               plan de diseño, análisis de licencia, capturas de pantalla
```

El registro `crates/pm-server/src/modules.rs` es la **única fuente de verdad** de
lo que existe como módulo. Del lado del frontend, `apps/ui/src/modules/index.ts`
solo mapea un `id` a un componente. Añadir un módulo = escribirlo en el registro,
sin tocar el núcleo.

## Tres convenciones que no son negociables

- **La hora es la hora local del hospital**, no la del navegador ni la del
  servidor. Todo pasa por `apps/ui/src/hospitalTime.ts`. Un reloj que contradice
  el reloj del servicio es peor que no tener reloj.
- **Una disponibilidad nunca se guarda dos veces.** Los módulos ponen y levantan
  un `bed_blocks` (Candado); `beds.is_active` *no* es el interruptor de
  mantenimiento.
- **Una unidad sin horarios configurados está cerrada**, no abierta. Leer el
  silencio de forma permisiva es la respuesta que hace daño.

Otras reglas, todas surgidas de bugs reales, están en
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Gates

Ninguno de estos comandos es decorativo; cada uno ya ha cazado un bug real.

```bash
cargo test --workspace              # 150 tests
node scripts/i18n-audit.mjs         # claves que faltan, huérfanas, pares de plural
npx tsc -b --force                  # 0 errores de tipo
node scripts/harness.ps1            # harness CRUD sobre base desechable
node scripts/import-test.mjs        # harness de importación de los catálogos de referencia
```

`i18n-audit.mjs` existe porque un barrido de navegador solo prueba los estados que
alcanzó: una cadena de error que solo salta en un conflicto puede quedarse en
bruto durante meses.

En Windows, `cargo` nativo está bloqueado por Smart App Control (`os error 4551`):
los builds pasan por la imagen `pm-builder`, incluidos los tests.

## Contribuir

Un módulo llega **por declaración** en `crates/pm-server/src/modules.rs`, no
modificando el núcleo: esa es la prueba de aceptación de que la plataforma cumple
lo que promete. Las convenciones de código, los gates y el porqué de cada uno están
en [`CONTRIBUTING.md`](CONTRIBUTING.md).

- Idea, pregunta, bug: abra un [issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues)
- Seguridad: **`info@ubiclouder.com`**, ver [`SECURITY.md`](SECURITY.md)

## El software es libre. Mantenerlo en producción cuesta.

Flux Hospitalier está bajo EUPL-1.2: lo copia, lo usa, lo modifica, y no nos debe
nada. No hay licencia que comprar — el código es suyo.

Pero un servidor de servicio funciona diez años. Hacen falta los parches de
seguridad, la recuperación tras un incidente, las evoluciones que el servicio pide,
y alguien a quien llamar a las seis de la mañana cuando el muro TV está en negro.

**Ubiclouder** sostiene el producto: despliegue en sus instalaciones, 100 % en su
propia infraestructura, mantenimiento con SLA, soporte y formación de los equipos.
Un contrato de mantenimiento en condiciones operativas, si quiere uno — no una
obligación, una opción.

👉 **Pedir presupuesto** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· 📞 **+352 27 99 78 51** (lunes–viernes, 9:00–18:00)

## Licencia

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

Elección motivada, no sufrida: el producto se distribuye copiando un binario al
servidor del servicio, así que el copyleft tiene efecto en cada despliegue; el
texto hace fe en francés y en otros 23 idiomas, lo que cambia el tiempo que tarda
un expediente ante el servicio jurídico de un centro; el artículo 2 concede las
patentes del licenciante, lo que MIT no habría hecho; y el artículo 5 abre la
compatibilidad hacia GPL, AGPL, EPL, CeCILL, MPL y LiLiQ-R si más tarde aparece
alguna necesidad de mezclar.

Es también la licencia que las administraciones europeas usan entre sí: un centro
público no tiene que renegociar lo que la Unión ya ha escrito.

La comparación completa con MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 y AGPL-3.0 —
conducida sobre el modelo real de distribución y sobre un árbol de dependencias
medido en 253 crates, **100 % permisivos** — está en
[`docs/license-analysis.md`](docs/license-analysis.md).

Las menciones de terceros, en particular los 21 crates bajo `Unicode-3.0` cuyo
texto debe viajar con los binarios, están en [`NOTICE`](NOTICE).

## Seguridad

Ver [`SECURITY.md`](SECURITY.md): canal privado de reporte, modelo de amenaza
(red local hospitalaria, sin exposición a Internet), endurecimiento para un
despliegue real, y lo que no cuenta como vulnerabilidad.

## Nota histórica

Este repositorio se inicializa **a posteriori**: las fases A (presentación de las
camas), B (framework de plataforma) y C (los seis módulos) se desarrollaron sin
historial. El estado commiteado aquí es el estado verde verificado de fin de la
fase C, más el módulo Plan Blanc. El historial de diseño, en cambio, está en
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
