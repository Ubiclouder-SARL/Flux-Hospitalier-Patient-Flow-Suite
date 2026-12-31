# Documentation — Plan blanc

User documentation for the **Plan blanc** module of **Flux Hospitalier — Patient Flow
Suite**: crisis management, from triggering to lifting. For day-to-day building
operations, see the [Logistics documentation](documentation-logistique.en.md).
French version: [Documentation Plan blanc](documentation-plan-blanc.md).

## Contents

- [What is a plan blanc](#what-is-a-plan-blanc)
- [Who does what](#who-does-what)
- [Lifecycle of a plan blanc](#lifecycle-of-a-plan-blanc)
- [Triggering](#triggering)
- [Crisis capacity](#crisis-capacity)
- [Call-ins](#call-ins)
- [Victim triage](#victim-triage)
- [Supervision cell](#supervision-cell)
- [Cross-check cell](#cross-check-cell)
- [Reconciliation — back to normal](#reconciliation--back-to-normal)
- [Dynamic forms](#dynamic-forms)
- [Crisis log](#crisis-log)
- [Lifting the plan blanc](#lifting-the-plan-blanc)
- [After the crisis](#after-the-crisis)

## What is a plan blanc

A plan blanc is triggered when an event exceeds normal operation: mass casualty
incident, epidemic, disaster in the building. Concretely, in the software, an active
plan blanc:

- opens **crisis beds** (temporary beds, separate from the ward's normal beds);
- gives access to the **crisis pages** (capacity, call-ins, triage, cells…) to every
  authorised account;
- keeps a **timestamped log** of every decision;
- ends with a **lifting** that tidies the crisis away and returns the building to normal
  operation.

Only one plan blanc is active at a time. The full history of past plans remains
consultable.

## Who does what

Access to the module is governed by the **module role "plan-blanc"**. The role
`crisis_manager` carries write rights on the crisis pages (trigger, triage, supervise,
lift). Other roles see the pages according to their level.

Shipped demonstration accounts: `demo-crisis` (role `crisis_manager`) and other `demo-*`
accounts — see the README for passwords and their disabling in production
(`seed --no-demo-accounts`).

## Lifecycle of a plan blanc

```
Triggering ──► Crisis capacity ──► Call-ins / Triage ──► Supervision + Cross-check
        ▲                                                         │
        │                                                         ▼
     Lifting ◄────────── Reconciliation (back to normal) ◄──────────┘
```

At any moment the **crisis log** records who did what and when. Every crisis page first
asks **which plan blanc you are working on** (the selector at the top of the page lists
the plans, most recent first).

## Triggering

Page **"Triggering"**. This is the module's front page: it shows the current plan blanc
(reason, person in charge, start time, requested beds) and lets you create the next one.

**Triggering a plan blanc** — button "New plan blanc", then in the dialog:

1. **Reason** — what is happening, in one sentence ("Tour bus accident on the A36").
2. **Triggering officer** — who makes the decision.
3. **Number of beds requested** — the target number of crisis beds to open.
4. **Start date and time** — pre-filled to now; adjust it if the triggering is regularised
   afterwards.

Then the button **"Trigger the plan blanc"**. If a plan is already active, the dialog
first asks you to **lift the current plan** — one plan blanc at a time.

**Correcting an active plan.** Reason, officer, requested beds and start time can be edited
from the record; each correction is dated, signed and traced in the log. This is designed
for reality: you trigger in an emergency and refine afterwards.

**Lifting from this page** is the mandatory preliminary step before triggering a new one;
the full lifting (with its report) is done on the "Lifting" page.

## Crisis capacity

Page **"Crisis capacity"**. The bed dashboard, crisis edition, **per unit**:

- **Ward beds / free beds** — normal capacity;
- **Crisis beds** — the temporary beds opened for the plan, with free / occupied /
  unavailable;
- **To free / to open** — the targets calculated from the beds requested at triggering:
  what still has to be freed in the ward and opened as crisis beds.

This is the page the crisis cell watches continuously to know whether the target is
reached. Counts are real time.

## Call-ins

Page **"Call-ins"**. The **call list** of people to bring in:

- **Add a person** — by name: a name, a role ("OR nurse", "night nursing assistant"…),
  the contact, and the time the person says they can be there (**expected presence**).
- **State** — each row tracks its called person: not yet called, notified, present…
- **Called by** — who made the call, so nobody calls twice.
- **Delegations** — who holds what now if a called person does not come. The field is
  deliberately free text: a fixed list would not survive a real building.

## Victim triage

Page **"Victim triage"**. Record the victims who have arrived: identity or description,
origin, severity (**triage severity**), destination. The page serves as a reference list
cross-checked with the cross-check cell; each row is timestamped.

## Supervision cell

Page **"Supervision cell"**. The command post: a consolidated view of the crisis state —
capacity, victims, call-ins — in one place, for the person coordinating. Reading and
arbitration; actions remain on their own pages.

## Cross-check cell

Page **"Cross-check cell"**. Cross-checking sources: what the different channels say
(arrivals, transfers, calls) is compared line by line to detect what is missing or counted
twice. This is the page that answers "how many do we really have?".

## Reconciliation — back to normal

Page **"Reconciliation"**. When the crisis subsides: bring counts and beds back to reality,
unit by unit, marking what is confirmed, discrepancy, or pending. This page prepares the
lifting — a plan blanc is not lifted without reconciliation done.

## Dynamic forms

Pages **"Dynamic forms"**. Lightweight forms created on the fly during the crisis
(censuses, needs, situation reports) and filled in by teams on phones. A form can be
published in seconds; responses flow back to the centraliser.

## Crisis log

Page **"Crisis log"**. The timestamped feed of the crisis: each note carries its time and
its author. The writing instruction fits in one sentence on the form: *"what was decided,
by whom, and why this way rather than another"*. Triggering, corrections and lifting write
there automatically; free notes are added with "Write to the log". The log is the legal
archive and the support for the after-action review — never pencil in what must be read
in ten years.

## Lifting the plan blanc

Page **"Lifting the plan blanc"**. The final gesture, deliberately single and documented:

1. Enter the **lifting reason** (what closes the crisis).
2. Check the **bed report** shown before confirmation: beds removed, beds withdrawn with
   history kept, beds put back out of service, beds left in place, beds that could not be
   closed (an occupied bed is not force-closed).
3. Confirm. The plan moves to the lifted state, crisis pages close again, normal operation
   resumes, and all of it is written to the log.

A crisis bed still occupied at lifting time **stays open**: the report flags it ("could not
be closed"), to be handled as a normal discharge from the Beds module.

## After the crisis

- Lifted plans remain consultable: capacity, triage, log, forms — everything is kept for
  the after-action review.
- The [crisis log](#crisis-log) of a lifted plan can be reread and exported; it is the
  centrepiece of the RETEX.
- Corrections made afterwards always happen in the application (they are dated and
  traced), never in a side file.

---

See also: [Logistics documentation](documentation-logistique.en.md) ·
[Installation and technical reference](../README.en.md)
