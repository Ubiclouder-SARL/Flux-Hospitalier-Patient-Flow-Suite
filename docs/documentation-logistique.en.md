# Documentation — Logistics

User documentation for the logistics modules of **Flux Hospitalier — Patient Flow
Suite**: everything that keeps the building running day to day, outside crisis
management. For crisis management, see the [Plan blanc documentation](documentation-plan-blanc.en.md).
French version: [Documentation Logistique](documentation-logistique.md).

## Contents

- [Before you start](#before-you-start)
- [Beds](#beds)
- [Meals](#meals)
- [Transports](#transports)
- [Services](#services)
- [Hygiene](#hygiene)
- [Equipment](#equipment)
- [Visits](#visits)
- [Wall displays](#wall-displays)
- [Good practice](#good-practice)

## Before you start

**Signing in.** Each staff member signs in with their own account. An account carries a
**global role**, a **per-module role** and a **list of units**. An empty unit list gives
access to the whole facility; otherwise you only see your units. If a page looks empty,
check your units and your module role first — that is almost always where it comes from.

**Real time.** Every page updates live: what a colleague does appears on your screen
without reloading. The "Refresh" button is for a screen that has been idle for a long
time, not for normal use.

**Units.** Almost every page has a unit selector at the top. It filters what you see; it
does not change the data.

**Time and date format** follows the interface language (French, English, German,
Spanish, Italian, Dutch, Polish).

## Beds

The heart of the suite: who is where, and how many places are left.

| Page | What it is for |
|---|---|
| **Bed cockpit** | Real-time overview: occupied, free, blocked beds, pending requests. It is the module's home page and the screen most wards leave open. |
| **Admissions** | Admit a patient: choose the patient (or create one), the unit, the bed. The bed is found here, not in the patient record. |
| **Discharges** | Close a stay: the bed is freed immediately for the cockpit. |
| **Bed blocks** | Take a bed out of service (technical fault, works, isolation) with a **reason** taken from the registry, and put it back in service when done. A blocked bed counts as unavailable: it will not be proposed. |
| **Use schedule** | Forward-looking view: expected movements, occupancy per day. |

**Bed requests.** A ward can request a bed; the request appears in the cockpit with an
expected response delay (setting `request_sla_minutes`, default 45 min). Past that delay
the request is escalated — it becomes more insistently visible. A request is handled from
the cockpit: accept it by assigning a bed, or refuse it with a reason.

## Meals

| Page | What it is for |
|---|---|
| **Ward orders** | The ward sends its meal orders (diets, quantities, times). This is the page the ward uses; the kitchen sees the queue. |
| **Kitchen queues** | The kitchen works orders by queue: what to prepare, what is in progress, what is ready. |
| **Menu cards** | Menus offered by period; the ward consults them to guide choices. |

Normal flow: the ward orders before the deadline → the order lands in the kitchen queue →
the kitchen prepares and marks it ready → the ward delivers.

## Transports

| Page | What it is for |
|---|---|
| **Dispatch queue** | All requested transports, in urgency order. This is the dispatcher's page: assign a vehicle and a driver there. |
| **Transport schedule** | Scheduled transports, by day and by hour. |
| **Fleet** | Available vehicles, their state, their schedules. |
| **Create a transport** | Request form: patient, reason, destination, desired slot, escort needed. |

A transport goes through three stages: **requested** (by the ward), **assigned** (by the
dispatcher, from the queue), **completed** (back to the queue or the schedule). As long as
it is not assigned it stays visible in the queue — nothing gets lost.

## Services

Appointments and equipment loans with internal providers (laboratory, imaging,
physiotherapy, laundry…).

| Page | What it is for |
|---|---|
| **Service appointments** | Book, move or cancel an appointment with a provider. |
| **Providers** | Who comes, on which days, and how many places are left. This is the reference when a request fails. |
| **Week schedule** | One row per provider, seven days, remaining places. |
| **Loan and rental** | Equipment lent or rented: who has it, for how long, when it comes back. |
| **Service catalogue** | The list of available services and their conditions. |

## Hygiene

| Page | What it is for |
|---|---|
| **Cleaning stations** | The zones kept by the cleaning team, with their expected visit frequency. |
| **Cleaning status** | The current state of each zone: done, in progress, overdue. The team marks visits as it walks the round. |
| **Rounds** | Round tracking by day and by team. |

The "Cleaning status" page is meant to be used on a phone from the corridor: one gesture
to mark a visit.

## Equipment

| Page | What it is for |
|---|---|
| **Maintenance orders** | Report a fault or a request for intervention on equipment, follow it through to closure. |
| **Equipment registry** | The inventory: each item, its location, its state, its history. |
| **Preventive maintenance plans** | Periodic due dates; what comes due is flagged before the fault occurs. |

The useful link: a fault reported from any page (for example a faulty bed from the
cockpit) must leave a **trace in the module** — a maintenance order and, if the bed is
taken out of service, a bed block with the technical reason.

## Visits

| Page | What it is for |
|---|---|
| **Visits hall** | Reception registers visitors: whom they visit, how many, at what time. This is the reception desk page. |
| **Visiting hours** | Authorised hours per unit; reception consults them to refuse or redirect. |

## Wall displays

Each logistics module has a **wall display** (ward nurses' station TV, hall): bed cockpit,
meal queues, transports, services, hygiene, equipment, visits reception. The display is
read-only — nobody touches anything — and refreshes by itself. It is reached through the
dedicated URL shown in the application.

## Good practice

1. **The bed is found in "Beds", not in the patient record.** Admissions, discharges,
   blocks: that is where daily work happens.
2. **A faulty bed = a bed block with a reason.** Without a reason, the bed just looks
   empty and someone will propose it.
3. **Work queues in display order.** Meals, transports, maintenance orders: pages are
   sorted for that.
4. **Never leave a request without a visible answer.** An accepted, refused or cancelled
   request must disappear from the other queues.
5. **Designed for phones.** All logistics pages can be consulted on a phone; buttons and
   fields are sized for thumbs.

---

Next: [Plan blanc documentation](documentation-plan-blanc.en.md) ·
[Installation and technical reference](../README.en.md)
