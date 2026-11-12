import { useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import { PrintButton } from '../print';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import type { BedTile as BedTileModel, Bootstrap, Cockpit, CurrentUser } from '../types';
import { buildIconIndex } from '../iconIndex';
import { SITUATION_CODES } from '../situations';
import {
  filtersToParams,
  isEmptyFilters,
  loadViews,
  paramsToFilters,
  persistViews,
  sameFilters,
  type SavedView,
  type ViewFilters,
} from '../savedViews';
import { BedTile } from '../components/BedTile';
import { Legend } from '../components/Legend';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';

// Board-level state filter options, in the order the legend shows them.
const BED_STATES = [
  'free',
  'occupied',
  'reserved',
  'cleaning',
  'blocked',
  'buffered',
  'out_of_service',
];

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
}

export function CockpitPage({ boot, user }: Props) {
  const { t, i18n } = useTranslation();
  const [searchParams, setSearchParams] = useSearchParams();
  const [data, setData] = useState<Cockpit | null>(null);
  const [selected, setSelected] = useState<BedTileModel | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [views, setViews] = useState<SavedView[]>(() => loadViews());
  const [newViewName, setNewViewName] = useState('');

  // One band/tag lookup for the whole board rather than a scan per tile.
  const index = useMemo(() => buildIconIndex(boot), [boot]);

  // The live filters live in the URL hash, so a view is bookmarkable and a
  // reload lands you exactly where you left off.
  const filters = useMemo(() => paramsToFilters(searchParams), [searchParams]);

  const setFilters = useCallback(
    (next: ViewFilters) => setSearchParams(filtersToParams(next), { replace: true }),
    [setSearchParams],
  );

  const patchFilter = useCallback(
    (key: keyof ViewFilters, value: string) =>
      setFilters({ ...filters, [key]: value || undefined }),
    [filters, setFilters],
  );

  // Which saved view (if any) the current filters match, for the dropdown.
  const activeViewName = useMemo(
    () => views.find((v) => sameFilters(v.filters, filters))?.name ?? '',
    [views, filters],
  );

  const applyView = useCallback(
    (name: string) => setFilters(views.find((v) => v.name === name)?.filters ?? {}),
    [views, setFilters],
  );

  const saveView = useCallback(() => {
    const name = newViewName.trim();
    if (!name) return;
    const next = [...views.filter((v) => v.name !== name), { name, filters }];
    setViews(next);
    persistViews(next);
    setNewViewName('');
  }, [newViewName, views, filters]);

  const deleteView = useCallback(() => {
    if (!activeViewName) return;
    const next = views.filter((v) => v.name !== activeViewName);
    setViews(next);
    persistViews(next);
  }, [views, activeViewName]);

  // Localised label for a boot entity carrying a per-locale `labels` map.
  const label = useCallback(
    (labels: Record<string, string>) =>
      labels?.[i18n.language] ?? labels?.fr ?? labels?.en ?? labels?.de ?? '',
    [i18n.language],
  );

  const situationTags = useMemo(
    () => boot.profile_tags.filter((tg) => SITUATION_CODES.includes(tg.code)),
    [boot],
  );

  const load = useCallback(async () => {
    try {
      setData(await api.cockpit());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  // The board is shared, so the WebSocket is what keeps every workstation in
  // step: a change on one reloads the board here the moment it lands. The slow
  // timer is only a safety net for the case where the socket died silently
  // behind a proxy without ever firing `close`.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  useEffect(() => {
    const timer = setInterval(() => void load(), 60_000);
    return () => clearInterval(timer);
  }, [load]);

  // Apply the unit filter, then — if any bed-level filter is active — narrow the
  // beds inside each room and drop rooms/units the filter leaves empty.
  const boards = useMemo(() => {
    const src = data?.boards ?? [];
    const bedFiltered = !!(
      filters.state ||
      filters.band ||
      filters.specialty ||
      filters.situation ||
      filters.q
    );
    return src
      .filter((b) => unitInScope(filters.unit ?? '', b.unit_id, boot))
      .map((b) => {
        if (!bedFiltered) return b;
        const rooms = b.rooms
          .map((r) => ({
            ...r,
            beds: r.beds.filter((bed) => {
              const p = bed.patient;
              if (filters.state && bed.state !== filters.state) return false;
              if (filters.band && p?.band_code !== filters.band) return false;
              if (filters.specialty && p?.specialty_code !== filters.specialty) return false;
              if (filters.situation && !p?.profile_tags.includes(filters.situation)) return false;
              if (filters.q) {
                const hay = `${bed.label} ${p?.display ?? ''}`.toLowerCase();
                if (!hay.includes(filters.q.toLowerCase())) return false;
              }
              return true;
            }),
          }))
          .filter((r) => r.beds.length > 0);
        return { ...b, rooms };
      })
      .filter((b) => b.rooms.length > 0);
  }, [data, filters]);

  return (
    <>
      <div className="page-head">
        <h1>{t('cockpit.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.beds.title', 'État des lits'),
              subtitle: `${t('cockpit.occupancy', 'Taux d’occupation')} : ${Math.round(data?.occupancy_rate ?? 0)} %`,
              landscape: true,
              tables: boards.map((unit) => ({
                heading: `${unit.code} — ${unit.name} · ${t('print.beds.free', { free: unit.totals.free, total: unit.totals.total })}`,
                columns: [
                  t('common.room'),
                  t('common.bed'),
                  t('common.state'),
                  t('common.patient'),
                  t('common.age'),
                  t('common.sex'),
                  t('common.specialty'),
                  t('common.notes'),
                ],
                rows: unit.rooms.flatMap((room) =>
                  room.beds.map((bed) => [
                    room.label,
                    bed.label,
                    t(`bedState.${bed.state}`, bed.state),
                    bed.patient?.display ?? '—',
                    bed.patient ? String(bed.patient.age) : '—',
                    bed.patient ? t(`sex.${bed.patient.sex}`, bed.patient.sex) : '—',
                    bed.patient?.specialty_code ?? '—',
                    bed.flags.length ? bed.flags.join(', ') : '',
                  ]),
                ),
              })),
              signature: t('print.beds.signature', 'Coordination'),
            })}
          />
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="beds" units={exportUnits(filters.unit ?? '', boot)} />}
      >
        <div className="filter-group views-group">
          <label>{t('cockpit.savedViews')}</label>
          <select value={activeViewName} onChange={(e) => applyView(e.target.value)}>
            <option value="">{t('cockpit.customView')}</option>
            {views.map((v) => (
              <option key={v.name} value={v.name}>
                {v.name}
              </option>
            ))}
          </select>
          <input
            type="text"
            className="view-name"
            placeholder={t('cockpit.viewNamePrompt')}
            value={newViewName}
            onChange={(e) => setNewViewName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') saveView();
            }}
          />
          <button onClick={saveView} disabled={!newViewName.trim()}>
            {t('cockpit.saveView')}
          </button>
          {activeViewName && (
            <button className="ghost" onClick={deleteView}>
              {t('cockpit.deleteView')}
            </button>
          )}
        </div>

        <ScopePicker
          boot={boot}
          value={filters.unit ?? ''}
          onChange={(s) => patchFilter('unit', s)}
          id="ck-scope"
        />

        <div className="filter-group">
          <label>{t('cockpit.state')}</label>
          <select value={filters.state ?? ''} onChange={(e) => patchFilter('state', e.target.value)}>
            <option value="">{t('cockpit.allStates')}</option>
            {BED_STATES.map((s) => (
              <option key={s} value={s}>
                {t(`bed.${s}`)}
              </option>
            ))}
          </select>
        </div>

        <div className="filter-group">
          <label>{t('cockpit.band')}</label>
          <select value={filters.band ?? ''} onChange={(e) => patchFilter('band', e.target.value)}>
            <option value="">{t('cockpit.allBands')}</option>
            {boot.bands.map((b) => (
              <option key={b.code} value={b.code}>
                {label(b.labels)}
              </option>
            ))}
          </select>
        </div>

        <div className="filter-group">
          <label>{t('cockpit.specialty')}</label>
          <select
            value={filters.specialty ?? ''}
            onChange={(e) => patchFilter('specialty', e.target.value)}
          >
            <option value="">{t('cockpit.allSpecialties')}</option>
            {boot.specialties.map((s) => (
              <option key={s.code} value={s.code}>
                {label(s.labels)}
              </option>
            ))}
          </select>
        </div>

        <div className="filter-group">
          <label>{t('cockpit.situation')}</label>
          <select
            value={filters.situation ?? ''}
            onChange={(e) => patchFilter('situation', e.target.value)}
          >
            <option value="">{t('cockpit.allSituations')}</option>
            {situationTags.map((tg) => (
              <option key={tg.code} value={tg.code}>
                {label(tg.labels)}
              </option>
            ))}
          </select>
        </div>

        <div className="filter-group search-group">
          <label>{t('cockpit.search')}</label>
          <input
            type="search"
            value={filters.q ?? ''}
            placeholder={t('cockpit.searchPlaceholder')}
            onChange={(e) => patchFilter('q', e.target.value)}
          />
        </div>

        {!isEmptyFilters(filters) && (
          <button className="ghost clear-filters" onClick={() => setFilters({})}>
            {t('cockpit.clearFilters')}
          </button>
        )}
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {!data && !error && <p>{t('common.loading')}</p>}

      {data && (
        <>
          <div className="card" style={{ marginBottom: '1rem' }}>
            <div className="totals-bar">
              <span className="t">
                <b>{data.totals.total}</b> {t('cockpit.totalBeds')}
              </span>
              <span className="t">
                <b style={{ color: 'var(--bed-free)' }}>{data.totals.free}</b> {t('bed.free')}
              </span>
              <span className="t">
                <b style={{ color: 'var(--bed-occupied)' }}>{data.totals.occupied}</b> {t('bed.occupied')}
              </span>
              <span className="t">
                <b style={{ color: 'var(--bed-cleaning)' }}>{data.totals.cleaning}</b> {t('bed.cleaning')}
              </span>
              <span className="t">
                <b style={{ color: 'var(--bed-blocked)' }}>{data.totals.blocked}</b> {t('bed.blocked')}
              </span>
              <span className="t" style={{ marginLeft: 'auto' }}>
                {t('cockpit.occupancyRate', { percent: data.occupancy_rate.toFixed(1) })}
              </span>
            </div>
            <div style={{ marginTop: '0.8rem' }}>
              <Legend />
            </div>
          </div>

          {boards.length === 0 && (
            <div className="empty">
              {isEmptyFilters(filters) ? t('cockpit.noUnits') : t('cockpit.noResults')}
            </div>
          )}

          {boards.map((unit) => (
            <section className="card unit-board" key={unit.unit_id}>
              <div className="unit-head">
                <h2>{unit.name}</h2>
                <span className="muted">{unit.code}</span>
                <span className="tally">
                  {unit.totals.occupied}/{unit.totals.total} {t('bed.occupied')}
                </span>
              </div>
              <div className="rooms">
                {unit.rooms.map((room) => (
                  <div className="room" key={room.room_id}>
                    <div className="room-head">
                      <strong>{room.label}</strong>
                      <span>
                        {room.capacity === 1 ? t('availability.singleOnly') : `${room.capacity}×`}
                      </span>
                      {room.gender_policy !== 'any' && (
                        <span className="policy">{room.gender_policy.replace('_', ' ')}</span>
                      )}
                    </div>
                    <div className="beds">
                      {room.beds.map((bed) => (
                        <BedTile
                          key={bed.bed_id}
                          bed={bed}
                          index={index}
                          lang={i18n.language}
                          onSelect={setSelected}
                        />
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            </section>
          ))}
        </>
      )}

      {selected && (
        <BedDetail
          bed={selected}
          boot={boot}
          user={user}
          onClose={() => setSelected(null)}
          onChanged={() => void load()}
        />
      )}
    </>
  );
}

function BedDetail({
  bed,
  boot,
  onClose,
}: {
  bed: BedTileModel;
  boot: Bootstrap;
  user: CurrentUser;
  onClose: () => void;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const specialty = boot.specialties.find((s) => s.code === bed.patient?.specialty_code);

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{bed.label}</h2>
          <span className={`badge ${bed.state === 'free' ? 'info' : 'warn'}`}>
            {t(`bed.${bed.state}`)}
          </span>
        </div>
        <div className="modal-body">
          <table>
            <tbody>
              <tr>
                <th>{t('common.grade')}</th>
                <td>{bed.grade}</td>
              </tr>
              {bed.patient && (
                <>
                  <tr>
                    <th>{t('entries.pickPatient')}</th>
                    <td>{bed.patient.display}</td>
                  </tr>
                  <tr>
                    <th>{t('availability.band')}</th>
                    <td>
                      {bed.patient.band_code ?? '—'} · {bed.patient.age}
                    </td>
                  </tr>
                  <tr>
                    <th>{t('availability.specialty')}</th>
                    <td>{specialty?.code ?? bed.patient.specialty_code ?? '—'}</td>
                  </tr>
                  <tr>
                    <th>{t('bed.moves')}</th>
                    <td>{bed.patient.move_count}</td>
                  </tr>
                </>
              )}
              {bed.movements.length > 0 && (
                <tr>
                  <th>{t('bed.arriving')} / {t('bed.leaving')}</th>
                  <td>
                    {bed.movements
                      .map((m) =>
                        new Date(m.scheduled_at).toLocaleString(undefined, {
                          dateStyle: 'short',
                          timeStyle: 'short',
                        }),
                      )
                      .join(' · ')}
                  </td>
                </tr>
              )}
              {bed.flags.length > 0 && (
                <tr>
                  <th>{t('common.reason')}</th>
                  <td>{bed.flags.join(', ')}</td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
        <div className="modal-foot">
          <button onClick={onClose}>{t('common.close')}</button>
        </div>
      </div>
    </div>
  );
}
