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

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function AvailabilityPage({ boot }: Props) {
  const { t } = useTranslation();
  const [from, setFrom] = useState(() => new Date().toISOString().slice(0, 16));
  const [to, setTo] = useState(() => {
    const d = new Date();
    d.setDate(d.getDate() + 1);
    return d.toISOString().slice(0, 16);
  });
  const [unitId, setUnitId] = useState('');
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
          from: new Date(from).toISOString(),
          to: new Date(to).toISOString(),
          unit_id: unitId || undefined,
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
  }, [from, to, unitId, band, specialtyId, minGrade, singleOnly]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <>
      <div className="page-head">
        <h1>{t('availability.title')}</h1>
      </div>

      {error && <p className="error-text">{error}</p>}

      <div className="card">
        <div className="grid-controls">
          <div>
            <label>{t('common.from')}</label>
            <input type="datetime-local" value={from} onChange={(e) => setFrom(e.target.value)} />
          </div>
          <div>
            <label>{t('common.to')}</label>
            <input type="datetime-local" value={to} onChange={(e) => setTo(e.target.value)} />
          </div>
          <div>
            <label>{t('cockpit.filterUnit')}</label>
            <select value={unitId} onChange={(e) => setUnitId(e.target.value)}>
              <option value="">{t('cockpit.allUnits')}</option>
              {boot.units.map((u) => (
                <option key={u.id} value={u.id}>
                  {u.name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label>{t('availability.band')}</label>
            <select value={band} onChange={(e) => setBand(e.target.value)}>
              <option value="">{t('common.all')}</option>
              {boot.bands.map((b) => (
                <option key={b.code} value={b.code}>
                  {b.code}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label>{t('availability.specialty')}</label>
            <select value={specialtyId} onChange={(e) => setSpecialtyId(e.target.value)}>
              <option value="">{t('common.all')}</option>
              {boot.specialties.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.code}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label>{t('availability.minGrade')}</label>
            <select value={minGrade} onChange={(e) => setMinGrade(e.target.value)}>
              <option value="">{t('common.all')}</option>
              {[1, 2, 3, 4, 5].map((g) => (
                <option key={g} value={g}>
                  ≥ {g}
                </option>
              ))}
            </select>
          </div>
          <label style={{ display: 'flex', alignItems: 'center', gap: '0.4rem', marginTop: '1.4rem' }}>
            <input
              type="checkbox"
              style={{ width: 'auto' }}
              checked={singleOnly}
              onChange={(e) => setSingleOnly(e.target.checked)}
            />
            {t('availability.singleOnly')}
          </label>
        </div>
      </div>

      {data && (
        <div className="card">
          <h2>{t('availability.found', { count: data.results.length })}</h2>
          {data.results.length === 0 ? (
            <div className="empty">{t('common.noResults')}</div>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>{t('admin.blocks.bed')}</th>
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
