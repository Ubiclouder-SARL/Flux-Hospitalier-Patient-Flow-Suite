/**
 * "Where is there a bed?" — the availability explorer.
 *
 * Filters are deliberately narrow rather than a free-form query: on a ward the
 * question is always "a bed for <this kind of patient> in <this window>", and
 * every filter here maps to a constraint the policy engine also enforces, so
 * what looks available here will actually pass the check there.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import type { AvailabilityResponse, Bootstrap } from '../types';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, scopeUnitIds, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';
import { inputToIso, zonedInputValue } from '../hospitalTime';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function AvailabilityPage({ boot }: Props) {
  const { t } = useTranslation();
  // Both ends of the window are hospital wall-clock. Seeding from UTC and
  // reading back with `new Date()` only agrees when the browser happens to
  // sit in the hospital's zone.
  const tz = boot.hospital?.timezone;
  const [from, setFrom] = useState(() => zonedInputValue(tz));
  const [to, setTo] = useState(() => zonedInputValue(tz, new Date(Date.now() + 86_400_000)));
  const [scope, setScope] = useState('');
  const [band, setBand] = useState('');
  const [specialtyId, setSpecialtyId] = useState('');
  const [minGrade, setMinGrade] = useState('');
  const [singleOnly, setSingleOnly] = useState(false);
  const [data, setData] = useState<AvailabilityResponse | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setData(
        await api.availability({
          from: inputToIso(from, tz),
          to: inputToIso(to, tz),
          units: scope ? scopeUnitIds(scope, boot).join(',') : undefined,
          band: band || undefined,
          specialty_id: specialtyId || undefined,
          min_grade: minGrade || undefined,
          single_only: singleOnly ? 'true' : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [from, to, scope, band, specialtyId, minGrade, singleOnly, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <>
      <div className="page-head">
        <h1>{t('availability.title')}</h1>
      </div>

      {error && <p className="error-text">{error}</p>}

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="beds" units={exportUnits(scope, boot)} />}
      >
        <div className="filter-group">
          <label htmlFor="av-from">{t('common.from')}</label>
          <input
            id="av-from"
            type="datetime-local"
            value={from}
            onChange={(e) => setFrom(e.target.value)}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="av-to">{t('common.to')}</label>
          <input
            id="av-to"
            type="datetime-local"
            value={to}
            onChange={(e) => setTo(e.target.value)}
          />
        </div>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="av-scope" />
        <div className="filter-group">
          <label htmlFor="av-band">{t('availability.band')}</label>
          <select id="av-band" value={band} onChange={(e) => setBand(e.target.value)}>
            <option value="">{t('common.all')}</option>
            {boot.bands.map((b) => (
              <option key={b.code} value={b.code}>
                {b.code}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="av-spec">{t('availability.specialty')}</label>
          <select id="av-spec" value={specialtyId} onChange={(e) => setSpecialtyId(e.target.value)}>
            <option value="">{t('common.all')}</option>
            {boot.specialties.map((s) => (
              <option key={s.id} value={s.id}>
                {s.code}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="av-grade">{t('availability.minGrade')}</label>
          <select id="av-grade" value={minGrade} onChange={(e) => setMinGrade(e.target.value)}>
            <option value="">{t('common.all')}</option>
            {[1, 2, 3, 4, 5].map((g) => (
              <option key={g} value={g}>
                ≥ {g}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="av-single">{t('availability.singleOnly')}</label>
          <span className="filter-check">
            <input
              id="av-single"
              type="checkbox"
              checked={singleOnly}
              onChange={(e) => setSingleOnly(e.target.checked)}
            />
          </span>
        </div>
      </FilterBar>

      {data && (
        <div className="card">
          <h2>{t('availability.found', { count: data.results.length })}</h2>
          {data.results.length === 0 ? (
            <div className="empty">{t('common.noResults')}</div>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>{t('common.bed')}</th>
                  <th>{t('common.of')}</th>
                  <th>{t('common.grade')}</th>
                  <th>{t('availability.freesAt')}</th>
                </tr>
              </thead>
              <tbody>
                {data.results.map((b) => (
                  <tr key={b.bed_id}>
                    <td>{b.bed_label}</td>
                    <td className="muted">
                      {b.room_label} ({b.room_capacity}) · {b.unit_name}
                    </td>
                    <td>{b.grade}</td>
                    <td className="muted">
                      {b.frees_at ? new Date(b.frees_at).toLocaleString() : '—'}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}

          <h3 style={{ marginTop: '1.2rem' }}>{t('availability.perUnit')}</h3>
          <table>
            <tbody>
              {data.by_unit.map((u) => (
                <tr key={u.unit_id}>
                  <td>{u.unit_name}</td>
                  <td>{u.free_count}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
