/**
 * Services wall.
 *
 * Rotation is by urgency rather than by category: what is late and what is
 * still in a departing patient's hands comes before the appointment timeline,
 * because those are the two things that cost money if nobody acts, and the
 * appointment schedule is the thing that runs whether or not anyone watches it.
 *
 * The pool slide answers the question a ward actually phones in to ask — is
 * there a free TV / fridge / wheelchair — without anyone having to phone.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { hourInZone } from '../../hospitalTime';
import type { Bootstrap, PoolLine, ServiceBooking, ServiceLoan } from '../../types';

const INTERVALS = [10, 15, 20, 30];

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function ServiceBoardPage({ boot }: Props) {
  const { t } = useTranslation();
  // The TV on the wall shows the hospital's clock, not the browser's. A
  // screen that disagrees with the ward's own clock is worse than no screen.
  const tz = boot.hospital?.timezone;
  const navigate = useNavigate();
  const [bookings, setBookings] = useState<ServiceBooking[]>([]);
  const [pending, setPending] = useState<ServiceLoan[]>([]);
  const [loans, setLoans] = useState<ServiceLoan[]>([]);
  const [pool, setPool] = useState<PoolLine[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      const [b, p, l, pl] = await Promise.all([
        api.services.bookings({ status: 'booked,confirmed' }),
        api.services.pendingDischarge(),
        api.services.loans({ state: 'overdue' }),
        api.services.pool(),
      ]);
      setBookings(b);
      setPending(p);
      setLoans(l);
      setPool(pl);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'services', () => void load(), ['bed.']), () => void load());

  // Only slides with something on them get a turn.
  const slides = useMemo(() => {
    const out: { key: string; color: string }[] = [];
    // Red, not the slate we use for a blocked bed: a departing patient still
    // holding our property is the one thing here that is unrecoverable after
    // the moment passes.
    if (pending.length > 0) out.push({ key: 'discharge', color: 'var(--severity-block)' });
    if (loans.length > 0) out.push({ key: 'overdue', color: 'var(--severity-warn)' });
    if (bookings.length > 0) out.push({ key: 'today', color: 'var(--accent)' });
    if (pool.length > 0) out.push({ key: 'pool', color: 'var(--bed-free)' });
    return out;
  }, [pending.length, loans.length, bookings.length, pool.length]);

  const rotate = slides.length > 1;
  useEffect(() => {
    if (!playing || !rotate) return;
    const id = setInterval(() => setCursor((c) => (c + 1) % slides.length), intervalSec * 1000);
    return () => clearInterval(id);
  }, [playing, rotate, slides.length, intervalSec]);

  useEffect(() => {
    if (cursor >= slides.length) setCursor(0);
  }, [slides.length, cursor]);

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    const h = () => setIsFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', h);
    return () => document.removeEventListener('fullscreenchange', h);
  }, []);

  const slide = slides[cursor];
  const totalFree = pool.reduce((n, p) => n + p.free, 0);

  const hours = useMemo(() => {
    const m = new Map<string, ServiceBooking[]>();
    for (const b of bookings) {
      const key = hourInZone(b.scheduled_at, tz);
      const list = m.get(key) ?? [];
      list.push(b);
      m.set(key, list);
    }
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [bookings, tz]);

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('service.board.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          <span>
            <b style={{ color: 'var(--severity-block)' }}>{pending.length}</b>{' '}
            {t('service.rentals.pendingDischarge')}
          </span>
          <span>
            <b style={{ color: 'var(--severity-warn)' }}>{loans.length}</b>{' '}
            {t('service.rentals.overdue')}
          </span>
          <span>
            <b style={{ color: 'var(--accent)' }}>{bookings.length}</b> {t('service.board.today')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-free)' }}>{totalFree}</b> {t('service.rentals.free')}
          </span>
        </div>

        <div className="wall-controls">
          {rotate && (
            <>
              <button onClick={() => setPlaying((p) => !p)}>
                {playing ? t('wall.pause') : t('wall.play')}
              </button>
              <select
                value={intervalSec}
                onChange={(e) => setIntervalSec(Number(e.target.value))}
                title={t('wall.rotateEvery')}
              >
                {INTERVALS.map((s) => (
                  <option key={s} value={s}>
                    {s}s
                  </option>
                ))}
              </select>
            </>
          )}
          <button
            onClick={() =>
              document.fullscreenElement
                ? void document.exitFullscreen?.()
                : void document.documentElement.requestFullscreen?.()
            }
          >
            {isFs ? t('wall.exitFullscreen') : t('wall.fullscreen')}
          </button>
          <button className="ghost" onClick={() => navigate('/services/bookings')}>
            {t('wall.exit')}
          </button>
        </div>

        <div className="wall-clock">
          {new Intl.DateTimeFormat('en-GB', {
            timeZone: tz || 'UTC',
            hour: '2-digit',
            minute: '2-digit',
            second: '2-digit',
            hour12: false,
          }).format(now)}
        </div>
      </header>

      {error && <div className="wall-error">{error}</div>}

      {!slide && !error ? (
        <div className="wall-empty">{t('service.board.empty')}</div>
      ) : (
        <div className="wall-body">
          {slide?.key === 'discharge' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--severity-block)' }}>
                  <Icon name="warn" size={20} /> {t('service.rentals.dischargeTitle')}
                </h2>
                <span className="tally">
                  {t('service.board.itemCount', { count: pending.length })}
                </span>
              </div>
              <div className="tp-wall-list">
                {pending.map((l) => (
                  <div className="tp-wall-item overdue" key={l.id}>
                    <div className="tp-wall-patient">{l.patient_name}</div>
                    <div className="tp-wall-meta">
                      <span className="chip">{l.asset_label}</span>
                      <span className="chip">
                        {t(`service.rentals.poolKind.${l.asset_kind}`, { defaultValue: l.asset_kind })}
                      </span>
                      <span className="chip">
                        {[l.unit_name, l.room_label].filter(Boolean).join(' · ') || '—'}
                      </span>
                      {l.days_overdue > 0 && (
                        <span className="chip overdue">
                          {t('service.rentals.daysOver', { days: l.days_overdue })}
                        </span>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}

          {slide?.key === 'overdue' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--severity-warn)' }}>
                  {t('service.rentals.overdue')}
                </h2>
                <span className="tally">
                  {t('service.board.itemCount', { count: loans.length })}
                </span>
              </div>
              <div className="tp-wall-list">
                {loans.map((l) => (
                  <div className="tp-wall-item" key={l.id}>
                    <div className="tp-wall-top">
                      <span className="tp-wall-patient">{l.asset_label}</span>
                      <span className="tp-wall-late">
                        <Icon name="warn" size={16} />
                        {t('service.rentals.daysOver', { days: l.days_overdue })}
                      </span>
                    </div>
                    <div className="tp-wall-meta">
                      <span className="chip">{l.patient_name}</span>
                      <span className="chip">
                        {[l.unit_name, l.room_label].filter(Boolean).join(' · ') || '—'}
                      </span>
                      <span className="chip">
                        {t('service.rentals.due')}{' '}
                        {l.due_at ? new Date(l.due_at).toLocaleDateString() : '—'}
                      </span>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}

          {slide?.key === 'today' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--accent)' }}>{t('service.board.today')}</h2>
                <span className="tally">
                  {t('service.board.apptCount', { count: bookings.length })}
                </span>
              </div>
              <div className="svc-hour-grid">
                {hours.map(([hour, rows]) => (
                  <div className="svc-hour" key={hour}>
                    <div className="svc-hour-label">{hour}</div>
                    {rows.map((b) => (
                      <div className="svc-hour-item" key={b.id}>
                        <strong>{b.item_label}</strong>
                        <span>{b.patient_name}</span>
                        <span className="chip">{b.unit_name ?? '—'}</span>
                      </div>
                    ))}
                  </div>
                ))}
              </div>
            </section>
          )}

          {slide?.key === 'pool' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--bed-free)' }}>{t('service.rentals.poolTitle')}</h2>
                <span className="tally">{t('service.board.freeUnits', { count: totalFree })}</span>
              </div>
              <div className="pool-wall-grid">
                {pool.map((p) => (
                  <div
                    className={`pool-wall-line${p.free > 0 ? ' has-free' : ' sold-out'}`}
                    key={p.kind}
                  >
                    <div className="pool-wall-kind">
                      {t(`service.rentals.poolKind.${p.kind}`, { defaultValue: p.kind })}
                    </div>
                    <div className="pool-wall-free">{p.free}</div>
                    <div className="pool-wall-split">
                      {t('service.rentals.poolSplit', { out: p.out, down: p.down })}
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>
      )}

      {rotate && (
        <footer className="wall-footer">
          <div className="wall-dots">
            {slides.map((s, i) => (
              <button
                key={s.key}
                className={`dot${i === cursor ? ' active' : ''}`}
                style={{ background: s.color }}
                onClick={() => {
                  setCursor(i);
                  setPlaying(false);
                }}
                title={t(`service.board.${s.key}`)}
                aria-label={t(`service.board.${s.key}`)}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${slides.length}`}</div>
        </footer>
      )}
    </div>
  );
}
