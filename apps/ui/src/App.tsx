/**
 * Auth gate plus the router.
 *
 * HashRouter rather than BrowserRouter: the SPA is served by rust-embed off a
 * static path inside the executable, where there is no rewrite rule to send
 * unknown paths back to index.html. A hash route works without any server-side
 * configuration, which keeps the "copy one exe to the ward server" story true.
 *
 * From Phase B the shell is module-aware but not module-specific. It reads the
 * registry the backend ships and builds a module selector, the active module's
 * nav, and a generic wall host from it. It never names a module — adding one
 * means editing the registry and mapping a component, not this file.
 */
import { useCallback, useEffect, useState } from 'react';
import { HashRouter, Navigate, Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api, ApiError, setCsrf } from './api';
import type { Bootstrap, CurrentUser, ModuleView } from './types';
import { TopBar } from './components/TopBar';
import { BrandMark } from './components/BrandMark';
import { Icon } from './components/Icon';
import { ModuleNotice } from './components/ModuleNotice';
import { PrintProvider } from './print';
import { LoginPage } from './pages/Login';
import {
  MODULE_PAGES,
  MODULE_WALLS,
  findModule,
  homePath,
  moduleForPath,
  moduleViews,
  visibleNav,
} from './modules';

/**
 * The pre-module URLs.
 *
 * Bookmarks, the kiosk script and the wall configs written before Phase B all
 * point at these. A redirect costs one line; forty ward terminals with a dead
 * bookmark does not.
 */
const LEGACY_PATHS: [string, string][] = [
  ['/cockpit', '/lits/cockpit'],
  ['/entries', '/lits/entries'],
  ['/exits', '/lits/exits'],
  ['/planning', '/lits/planning'],
  ['/availability', '/lits/availability'],
  ['/negotiation', '/lits/negotiation'],
  ['/admin', '/lits/admin'],
];

export function App() {
  const { t } = useTranslation();
  const [user, setUser] = useState<CurrentUser | null>(null);
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  const [checking, setChecking] = useState(true);

  const signOut = useCallback(async () => {
    try {
      await api.logout();
    } catch {
      // A logout that fails server-side still has to clear the client; leaving a
      // live credential behind would strand the next user on a shared terminal.
    }
    setCsrf(null);
    setUser(null);
    setBoot(null);
  }, []);

  useEffect(() => {
    // Ask, rather than guess. The session is an httpOnly cookie, so the app
    // cannot inspect it — the only way to know whether this terminal is signed
    // in is to try. `/api/auth/me` is a GET, so it needs no CSRF token, which
    // is also what lets a terminal that lost its local copy (cleared storage, a
    // second tab) recover the token from the session it already has instead of
    // being bounced to the login screen for nothing.
    (async () => {
      try {
        const [me, b] = await Promise.all([api.me(), api.bootstrap()]);
        if (me.csrf_token) setCsrf(me.csrf_token);
        setUser(me);
        setBoot(b);
      } catch (e) {
        if (e instanceof ApiError && e.status === 401) setCsrf(null);
      } finally {
        setChecking(false);
      }
    })();
  }, []);

  if (checking) {
    return (
      <div className="login-wrap">
        <div className="login-card">{t('common.loading')}</div>
      </div>
    );
  }

  if (!user || !boot) {
    return (
      <LoginPage
        onSignedIn={(u, b) => {
          setUser(u);
          setBoot(b);
        }}
      />
    );
  }

  return (
    <HashRouter>
      <PrintProvider hospitalName={boot.hospital?.name} timezone={boot.hospital?.timezone}>
        <Shell boot={boot} user={user} signOut={signOut} />
      </PrintProvider>
    </HashRouter>
  );
}

/**
 * Chooses the frame for the current route. Wall / TV mode is a chrome-free
 * full-screen presentation, so it renders outside the normal app shell rather
 * than inside `<main>`.
 *
 * Exported so the shell can be rendered in isolation when checking the module
 * wiring, without going through the auth gate.
 */
export function Shell({
  boot,
  user,
  signOut,
}: {
  boot: Bootstrap;
  user: CurrentUser;
  signOut: () => void;
}) {
  const { t } = useTranslation();
  const location = useLocation();
  const path = location.pathname;

  // Below the desktop breakpoint the rail folds into an off-canvas drawer.
  // It used to simply disappear, which left a tablet or a phone with no way
  // to reach any other page — a screen you can only ever leave by typing a
  // URL is not a screen.
  const [navOpen, setNavOpen] = useState(false);

  // Arriving anywhere new closes the drawer: the tap that navigated was a
  // choice of destination, not a wish to keep the menu covering the page.
  useEffect(() => {
    setNavOpen(false);
  }, [path]);

  if (path === '/wall' || path.startsWith('/wall/')) {
    return <WallHost boot={boot} user={user} path={path} />;
  }

  const active = moduleForPath(boot, path);

  return (
    <div className={`app-shell${navOpen ? ' nav-open' : ''}`}>
      <div className="brand">
        <button
          type="button"
          className="nav-toggle"
          aria-label={navOpen ? t('nav.closeMenu') : t('nav.openMenu')}
          aria-expanded={navOpen}
          aria-controls="app-sidenav"
          onClick={() => setNavOpen((v) => !v)}
        >
          <Icon name={navOpen ? 'close' : 'menu'} size={18} />
        </button>
        {/* The product title leads and the hospital sits under it. It used to
            be the other way round, which meant the name the product was
            given never appeared anywhere inside the app — only on the
            login card. The hospital is still here, as the instance line,
            which is what it actually is. */}
        <BrandMark as="strong" size="sm" fallbackTagline={boot.hospital?.name} />
      </div>

      <TopBar user={user} onSignOut={signOut} hospitalName={boot.hospital?.name} />

      {/* The scrim is the other half of the drawer: it is what tells the
          finger that tapping outside dismisses, and it stops a stray tap
          landing on the page behind. */}
      <div
        className="nav-scrim"
        onClick={() => setNavOpen(false)}
        aria-hidden={!navOpen}
      />

      <nav className="sidenav" id="app-sidenav">
        <div className="module-rail" role="group" aria-label={t('module.selector')}>
          {moduleViews(boot).map((m) => (
            <ModuleTab key={m.id} view={m} active={active?.id === m.id} />
          ))}
        </div>

        {active?.openable && (
          <div className="module-nav">
            {visibleNav(active, user.role).map((item) => (
              <NavTab key={item.path} path={item.path} label={item.label_key} icon={item.icon} />
            ))}
          </div>
        )}
      </nav>

      <main className="main">
        <Routes>
          <Route path="/" element={<Navigate to={homePath(boot)} replace />} />

          {moduleViews(boot).map((m) => {
            const Page = MODULE_PAGES[m.id];
            return (
              <Route
                key={m.id}
                path={`/${m.id}/*`}
                element={
                  Page && m.openable ? (
                    <Page boot={boot} user={user} module={m} />
                  ) : (
                    <ModuleNotice module={m} />
                  )
                }
              />
            );
          })}

          {LEGACY_PATHS.map(([from, to]) => (
            <Route key={from} path={from} element={<Navigate to={to} replace />} />
          ))}

          <Route path="*" element={<Navigate to={homePath(boot)} replace />} />
        </Routes>
      </main>
    </div>
  );
}

/**
 * The wall / TV host.
 *
 * `#/wall` opens the first module's board; `#/wall/<module>` opens a specific
 * one. Every wall a hospital hangs on a wall is this one route, which is why
 * `kiosk.ps1` never has to change when a module arrives.
 */
function WallHost({
  boot,
  user,
  path,
}: {
  boot: Bootstrap;
  user: CurrentUser;
  path: string;
}) {
  const id = path.split('/')[2] || 'lits';
  const mod = findModule(boot, id);
  const Wall = mod ? MODULE_WALLS[mod.id] : undefined;

  if (Wall && mod?.accessible) {
    return <Wall boot={boot} user={user} module={mod} />;
  }
  return <ModuleNotice module={mod} />;
}

/**
 * One module in the selector.
 *
 * Locked and not-yet-built modules stay visible rather than disappearing. A
 * selector that hides the roadmap looks broken to the people who were promised
 * it; one that shows the state tells them who to ask.
 */
function ModuleTab({ view, active }: { view: ModuleView; active: boolean }) {
  const { t } = useTranslation();
  const navigate = useNavigate();

  const state = !view.accessible ? 'locked' : !view.available ? 'soon' : 'live';
  const target = view.openable ? view.default_path : `/${view.id}`;
  const label = t(view.label_key);

  return (
    <a
      href={`#${target}`}
      className={`module-item ${state}${active ? ' active' : ''}`}
      title={t(`moduleState.${state}`, { module: label })}
      aria-current={active ? 'page' : undefined}
      onClick={(e) => {
        e.preventDefault();
        navigate(target);
      }}
    >
      <Icon name={view.icon} size={18} title={label} />
      <span className="module-label">{label}</span>
      {state !== 'live' && <span className="module-state">{t(`moduleState.short.${state}`)}</span>}
    </a>
  );
}

/** Nav entry that marks itself active from the current location. */
function NavTab({ path, label, icon }: { path: string; label: string; icon: string }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const location = useLocation();
  const active = location.pathname === path || location.pathname.startsWith(`${path}/`);

  return (
    <a
      href={`#${path}`}
      className={active ? 'active' : undefined}
      onClick={(e) => {
        e.preventDefault();
        navigate(path);
      }}
    >
      <Icon name={icon} size={15} />
      {t(label)}
    </a>
  );
}
