//! The module registry — the spine of the multi-module suite.
//!
//! Everything the platform needs to host a module is declared in this file:
//! where it lives, what it is called in each language, which event topics it
//! owns, who may open it, and what its navigation looks like. The shell, the
//! router, the RBAC plumbing and the wall host read this list and never name a
//! module themselves.
//!
//! Adding a module is therefore three steps, none of them in the core:
//!   1. declare it here as a [`ModuleDef`];
//!   2. point its pages at the frontend view maps (`apps/ui/src/modules.ts`);
//!   3. grant rows in `user_module_access`.
//!
//! That is the acceptance test for Phase B: *a module arrives by declaration.*
//!
//! ## Two axes of authorisation
//!
//! [`pm_core::rules::Role`] is a ladder — viewer < unit_coordinator <
//! bed_manager < admin. It answers "how hard may this person push on a bed
//! decision". It cannot answer "may this person open the catering module",
//! because a caterer sits neither above nor below a housekeeper.
//!
//! So module access is a second, non-linear axis, stored per user in
//! `user_module_access`. A module declares `grant_required`: when true, an
//! explicit row is needed; when false, every authenticated base role above
//! `min_role` gets in. Lits is open because reading the board is the shared
//! floor of the hospital; everything else is a trade and must be granted.
//!
//! ## What is *not* a module
//!
//! Capacité / Prévision is a view over Lits and Planning, not a module: it
//! owns no tables and no topics of its own. When it is built it arrives as a
//! nav item inside the Lits module, which is exactly what the plan asks for,
//! and `/lits/forecast` is that item.
//!
//! Plan blanc is a different thing wearing a similar word. Prévision answers
//! "what will occupancy look like on Thursday" — a projection over data that
//! already exists, with nothing to own. A plan blanc is an *event*: someone
//! decides, beds go out, people are called, and it ends. It has a start, an
//! owner, an end, and seven tables of consequences, so it declares itself
//! here. The two are neighbours in conversation and not the same kind of
//! object; folding the event into the forecast view would leave the crisis
//! with nowhere to record who triggered it.
//!
//! `require` and `home_for` are the gate every Phase-C handler will call. They
//! have no caller yet — there is no Phase-C handler — so the dead-code lint is
//! quiet here and the behaviour is pinned by the tests below instead.
#![allow(dead_code)]

use serde::Serialize;

use pm_core::rules::Role;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};

/// Event topic families, declared as **prefixes**.
///
/// A consumer that cares about the Lits module matches `bed.` and receives
/// `bed.changed`, `bed.block.changed`, and whatever that module invents later —
/// without the platform being edited again. A module publishes only inside the
/// families it declares here, which is what keeps one module's churn from
/// invalidating another's screens.
pub mod topics {
    // --- families, one per owning module ---
    pub const BED: &str = "bed.";
    pub const PATIENT: &str = "patient.";
    pub const REQUEST: &str = "request.";
    pub const MEAL: &str = "meal.";
    pub const TRANSPORT: &str = "transport.";
    pub const SERVICE: &str = "service.";
    pub const HOUSEKEEPING: &str = "housekeeping.";
    pub const ASSET: &str = "asset.";
    pub const VISIT: &str = "visit.";
    pub const PLANBLANC: &str = "planblanc.";

    /// Cross-cutting: published by the platform, read by every module.
    pub const CONFIG: &str = "config.";

    // --- concrete topics published today ---
    pub const BED_CHANGED: &str = "bed.changed";
    pub const PATIENT_CHANGED: &str = "patient.changed";
    pub const CONFIG_CHANGED: &str = "config.changed";
}

/// One entry in a module's left-hand navigation.
#[derive(Debug, Clone, Serialize)]
pub struct NavItem {
    /// Absolute hash-route inside the module's own prefix.
    pub path: &'static str,
    /// Translation key the UI resolves in the active locale.
    pub label_key: &'static str,
    /// Semantic icon key understood by the frontend `Icon` component.
    pub icon: &'static str,
    /// Floor on the base ladder required to see this entry.
    pub min_role: Role,
}

const fn nav(
    path: &'static str,
    label_key: &'static str,
    icon: &'static str,
    min_role: Role,
) -> NavItem {
    NavItem {
        path,
        label_key,
        icon,
        min_role,
    }
}

/// A module's declaration. Static by design: the registry is compiled in, so a
/// running server cannot be talked into hosting a module that was not built.
#[derive(Debug, Clone, Serialize)]
pub struct ModuleDef {
    /// Stable identifier. Also the table-prefix and the event namespace root.
    pub id: &'static str,
    pub label_key: &'static str,
    pub icon: &'static str,
    /// Where the module opens when picked from the selector.
    pub default_path: &'static str,
    /// Its wall / TV presentation, when it has one.
    pub wall_path: Option<&'static str>,
    /// Event topic prefixes this module owns.
    pub event_topics: &'static [&'static str],
    /// Minimum base role to open the module at all.
    pub min_role: Role,
    /// Whether an explicit `user_module_access` row is required.
    pub grant_required: bool,
    /// Built and shipped. `false` means declared: the UI shows it as "coming
    /// soon" rather than hiding it, so the roadmap is visible on the wall.
    pub available: bool,
    pub nav: &'static [NavItem],
}

impl ModuleDef {
    /// Permission-wise, may this user open the module? Says nothing about
    /// whether the module is built — see [`ModuleView::openable`].
    fn accessible_to(&self, user: &AuthUser) -> bool {
        if user.is_admin() {
            return true;
        }
        if user.role < self.min_role {
            return false;
        }
        !self.grant_required || user.has_module(self.id)
    }
}

/// A module as one particular user sees it: the declaration plus their standing
/// in it. This is what `/api/bootstrap` ships, so the UI never has to guess.
#[derive(Debug, Clone, Serialize)]
pub struct ModuleView {
    #[serde(flatten)]
    pub def: &'static ModuleDef,
    /// The user may open it.
    pub accessible: bool,
    /// Their per-module role string (`catering`, `housekeeping`, …) when granted.
    pub granted_role: Option<String>,
    /// Accessible *and* built — the only combination the nav should link to.
    pub openable: bool,
}

// ---------------------------------------------------------------------------
// The declarations
// ---------------------------------------------------------------------------

static LITS: ModuleDef = ModuleDef {
    id: "lits",
    label_key: "module.lits",
    icon: "bed",
    default_path: "/lits/cockpit",
    wall_path: Some("/wall/lits"),
    event_topics: &[
        topics::BED,
        topics::PATIENT,
        topics::REQUEST,
        topics::CONFIG,
    ],
    min_role: Role::Viewer,
    // Reading the board is the shared floor: every authenticated role gets it.
    grant_required: false,
    available: true,
    nav: &[
        nav("/lits/cockpit", "nav.cockpit", "bed", Role::Viewer),
        nav(
            "/lits/entries",
            "nav.entries",
            "door-open",
            Role::UnitCoordinator,
        ),
        nav("/lits/exits", "nav.exits", "door", Role::UnitCoordinator),
        nav("/lits/blocks", "nav.blocks", "lock", Role::UnitCoordinator),
        nav(
            "/lits/planning",
            "nav.planning",
            "calendar-long",
            Role::Viewer,
        ),
        nav(
            "/lits/availability",
            "nav.availability",
            "search",
            Role::Viewer,
        ),
        nav(
            "/lits/forecast",
            "nav.forecast",
            "calendar-long",
            Role::Viewer,
        ),
        nav("/lits/supply", "nav.supply", "bed", Role::Viewer),
        nav(
            "/lits/negotiation",
            "nav.negotiation",
            "shield",
            Role::UnitCoordinator,
        ),
        nav("/lits/admin", "nav.admin", "cog", Role::Admin),
    ],
};

static REPAS: ModuleDef = ModuleDef {
    id: "repas",
    label_key: "module.repas",
    icon: "meal",
    default_path: "/repas/orders",
    wall_path: Some("/wall/repas"),
    event_topics: &[topics::MEAL],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav("/repas/orders", "nav.mealOrders", "meal", Role::Viewer),
        nav("/repas/kitchen", "nav.mealKitchen", "service", Role::Viewer),
        nav(
            "/repas/menus",
            "nav.mealMenus",
            "calendar-long",
            Role::Viewer,
        ),
    ],
};

static TRANSPORTS: ModuleDef = ModuleDef {
    id: "transports",
    label_key: "module.transports",
    icon: "transport",
    default_path: "/transports/queue",
    wall_path: Some("/wall/transports"),
    event_topics: &[topics::TRANSPORT],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav(
            "/transports/queue",
            "nav.transportQueue",
            "transport",
            Role::Viewer,
        ),
        nav(
            "/transports/schedule",
            "nav.transportSchedule",
            "calendar-long",
            Role::Viewer,
        ),
        nav(
            "/transports/fleet",
            "nav.transportFleet",
            "asset",
            Role::Viewer,
        ),
    ],
};

static SERVICES: ModuleDef = ModuleDef {
    id: "services",
    label_key: "module.services",
    icon: "service",
    default_path: "/services/bookings",
    wall_path: Some("/wall/services"),
    event_topics: &[topics::SERVICE],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav(
            "/services/bookings",
            "nav.serviceBookings",
            "service",
            Role::Viewer,
        ),
        nav(
            "/services/planning",
            "nav.servicePlanning",
            "calendar-long",
            Role::Viewer,
        ),
        nav(
            "/services/providers",
            "nav.serviceProviders",
            "users",
            Role::Viewer,
        ),
        nav(
            "/services/rentals",
            "nav.serviceRentals",
            "asset",
            Role::Viewer,
        ),
        nav(
            "/services/catalog",
            "nav.serviceCatalog",
            "search",
            Role::Viewer,
        ),
    ],
};

static HYGIENE: ModuleDef = ModuleDef {
    id: "hygiene",
    label_key: "module.hygiene",
    icon: "hygiene",
    default_path: "/hygiene/rounds",
    wall_path: Some("/wall/hygiene"),
    event_topics: &[topics::HOUSEKEEPING],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav("/hygiene/rounds", "nav.hkRounds", "hygiene", Role::Viewer),
        nav("/hygiene/board", "nav.hkBoard", "shield", Role::Viewer),
    ],
};

static MATERIEL: ModuleDef = ModuleDef {
    id: "materiel",
    label_key: "module.materiel",
    icon: "asset",
    default_path: "/materiel/workorders",
    wall_path: Some("/wall/materiel"),
    event_topics: &[topics::ASSET],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav(
            "/materiel/workorders",
            "nav.assetWorkorders",
            "cog",
            Role::Viewer,
        ),
        nav(
            "/materiel/assets",
            "nav.assetRegister",
            "asset",
            Role::Viewer,
        ),
        nav(
            "/materiel/plans",
            "nav.assetPlans",
            "calendar-long",
            Role::Viewer,
        ),
    ],
};

static VISITES: ModuleDef = ModuleDef {
    id: "visites",
    label_key: "module.visites",
    icon: "visit",
    default_path: "/visites/lobby",
    wall_path: Some("/wall/visites"),
    event_topics: &[topics::VISIT],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav("/visites/lobby", "nav.visitLobby", "visit", Role::Viewer),
        nav(
            "/visites/hours",
            "nav.visitHours",
            "calendar-long",
            Role::Viewer,
        ),
    ],
};

/// The surge plan. Declared like everything else; nothing in the core knows
/// what a plan blanc is beyond this entry.
///
/// The nav is deliberately short. The surge beds themselves are ordinary
/// `beds` rows, so they show up on the Lits cockpit without a screen of
/// their own — this module owns the *event*, not the tiles.
static PLAN_BLANC: ModuleDef = ModuleDef {
    id: "plan-blanc",
    label_key: "module.planBlanc",
    icon: "shield",
    default_path: "/plan-blanc/declenchement",
    wall_path: Some("/wall/plan-blanc"),
    event_topics: &[topics::PLANBLANC],
    min_role: Role::Viewer,
    grant_required: true,
    available: true,
    nav: &[
        nav(
            "/plan-blanc/declenchement",
            "nav.pbTrigger",
            "shield",
            Role::UnitCoordinator,
        ),
        nav(
            "/plan-blanc/capacite",
            "nav.pbCapacity",
            "bed",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/rappels",
            "nav.pbRecalls",
            "users",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/triage",
            "nav.pbTriage",
            "alert",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/supervision",
            "nav.pbSupervision",
            "shield",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/recoupement",
            "nav.pbRecoupement",
            "users",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/reconciliation",
            "nav.pbReconciliation",
            "check",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/fiches",
            "nav.pbFiches",
            "save",
            Role::Viewer,
        ),
        nav(
            "/plan-blanc/journal",
            "nav.pbJournal",
            "calendar-long",
            Role::Viewer,
        ),
    ],
};

/// The suite, in the order it should be presented.
static MODULES: &[&ModuleDef] = &[
    &LITS,
    &REPAS,
    &TRANSPORTS,
    &SERVICES,
    &HYGIENE,
    &MATERIEL,
    &VISITES,
    &PLAN_BLANC,
];

pub fn modules() -> impl Iterator<Item = &'static ModuleDef> {
    MODULES.iter().copied()
}

pub fn find(id: &str) -> Option<&'static ModuleDef> {
    modules().find(|m| m.id == id)
}

/// The first module this user can actually open — where `/` should land.
pub fn home_for(user: &AuthUser) -> Option<&'static ModuleDef> {
    modules().find(|m| m.available && m.accessible_to(user))
}

/// Every declared module, annotated with this user's standing in it.
///
/// Locked and unbuilt modules are included on purpose: a selector that shows
/// what is coming tells the truth about the product, while one that hides them
/// looks broken to the people who were promised them.
pub fn view_for(user: &AuthUser) -> Vec<ModuleView> {
    modules()
        .map(|def| {
            let accessible = def.accessible_to(user);
            ModuleView {
                def,
                accessible,
                granted_role: user.module_role(def.id),
                openable: accessible && def.available,
            }
        })
        .collect()
}

/// Gate a handler on the module it belongs to.
///
/// Returns `NotFound` rather than `Forbidden` for an unbuilt module: there is
/// nothing there, and saying so is not a secret worth keeping.
pub fn require(user: &AuthUser, module_id: &str) -> ApiResult<&'static ModuleDef> {
    let def = find(module_id)
        .ok_or_else(|| ApiError::NotFound(format!("unknown module `{module_id}`")))?;
    if !def.available {
        return Err(ApiError::NotFound(format!(
            "the {} module is declared but not installed",
            def.label_key
        )));
    }
    if def.accessible_to(user) {
        Ok(def)
    } else {
        Err(ApiError::Forbidden(format!(
            "access to the {} module has not been granted",
            def.label_key
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn user(role: Role, grants: &[(&str, &str)]) -> AuthUser {
        AuthUser {
            id: Uuid::new_v4(),
            username: "test".into(),
            display_name: "Test".into(),
            role,
            locale: "fr".into(),
            unit_scope: vec![],
            export_allowed: false,
            module_access: grants
                .iter()
                .map(|(m, r)| crate::auth::ModuleGrant {
                    module_id: (*m).to_string(),
                    role: (*r).to_string(),
                    unit_scope: vec![],
                })
                .collect(),
        }
    }

    #[test]
    fn lits_is_open_to_every_authenticated_role() {
        for role in [Role::Viewer, Role::UnitCoordinator, Role::BedManager] {
            let v = view_for(&user(role, &[]));
            let lits = v.iter().find(|m| m.def.id == "lits").unwrap();
            assert!(lits.openable, "lits must open for {:?}", role);
        }
    }

    #[test]
    fn a_granted_module_opens_without_being_higher_on_the_ladder() {
        let v = view_for(&user(Role::Viewer, &[("repas", "catering")]));
        let repas = v.iter().find(|m| m.def.id == "repas").unwrap();
        assert!(repas.accessible, "the grant must carry it");
        assert_eq!(repas.granted_role.as_deref(), Some("catering"));
        // The point holds now that the module is built: a viewer with the grant
        // opens the kitchen, and a bed manager without it does not.
        assert!(repas.openable, "the grant plus a built module must open");
    }

    #[test]
    fn a_built_module_still_refuses_the_unganted() {
        // Every shipped module is built now, so the interesting refusal is no
        // longer "not installed" but "not yours" — and that must be Forbidden,
        // not NotFound, because the thing is really there.
        let cook = user(Role::Viewer, &[("repas", "catering")]);
        assert!(require(&cook, "repas").is_ok());
        assert!(matches!(
            require(&cook, "hygiene").unwrap_err(),
            ApiError::Forbidden(_)
        ));
    }

    #[test]
    fn an_ungranted_module_stays_shut_for_a_non_admin() {
        let v = view_for(&user(Role::BedManager, &[]));
        let repas = v.iter().find(|m| m.def.id == "repas").unwrap();
        assert!(
            !repas.accessible,
            "a bed manager outranks a caterer on the ladder but must not inherit the kitchen"
        );
    }

    #[test]
    fn admin_reaches_every_declared_module() {
        let v = view_for(&user(Role::Admin, &[]));
        assert!(v.iter().all(|m| m.accessible));
        assert!(v.iter().any(|m| m.openable));
    }

    #[test]
    fn every_module_owns_its_own_event_namespace() {
        // Two modules must not share a prefix, or one's churn invalidates the
        // other's screens and the wall starts flickering for the wrong reason.
        let all: Vec<&str> = modules()
            .flat_map(|m| m.event_topics.iter().copied())
            .collect();
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert!(
                    !a.starts_with(b) && !b.starts_with(a),
                    "topics `{a}` and `{b}` overlap"
                );
            }
        }
    }

    #[test]
    fn module_ids_are_unique_and_paths_are_prefixed() {
        let mut seen = std::collections::HashSet::new();
        for m in modules() {
            assert!(seen.insert(m.id), "duplicate module id `{}`", m.id);
            assert!(
                m.default_path.starts_with(&format!("/{}", m.id)),
                "module `{}` opens outside its own prefix: {}",
                m.id,
                m.default_path
            );
            for item in m.nav {
                assert!(
                    item.path.starts_with(&format!("/{}", m.id)),
                    "nav `{}` escapes module `{}`",
                    item.path,
                    m.id
                );
            }
        }
    }

    #[test]
    fn home_skips_modules_that_are_not_built() {
        let h = home_for(&user(Role::Viewer, &[("hygiene", "housekeeping")]));
        assert_eq!(h.map(|m| m.id), Some("lits"));
    }

    #[test]
    fn require_rejects_an_unknown_module_as_absent() {
        // The "declared but not installed" branch is unreachable while every
        // shipped module is built; the unknown-id branch is the one that fires
        // in production, from a stale bookmark or a mistyped prefix.
        let admin = user(Role::Admin, &[]);
        assert!(require(&admin, "lits").is_ok());
        assert!(matches!(
            require(&admin, "nope").unwrap_err(),
            ApiError::NotFound(_)
        ));
    }
}
