/**
 * Transport wall.
 *
 * The dispatcher board hung where the crew can see it. Rotation walks the
 * lanes in severity order — late, unassigned, scheduled, en route — because
 * that is the order in which a missed item stops being recoverable. Late is
 * first for the obvious reason; unassigned is second because it is the lane
 * that becomes late if nobody acts.
 *
 * The board reads from `/api/transports/board`, the same aggregation the
 * dispatcher uses, so the wall and the desk cannot disagree about what is
 * still on the road.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, TransportBoard as BoardData, TransportRequest } from '../../types';

const INTERVALS = [10, 15, 20, 30];

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function TransportBoardPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const [data, setData] = useState<BoardData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      setData(await api.transports.board());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'transports', () => void load(), ['bed.']), () => void load());

  const lanes = useMemo(() => {
    if (!data) return [];
    return [
      { key: 'late', items: data.late, color: 'var(--bed-blocked)' },
      { key: 'unscheduled', items: data.unscheduled, color: 'var(--severity-warn)' },
      { key: 'scheduled', items: data.scheduled, color: 'var(--accent)' },
      { key: 'en_route', items: data.en_route, color: 'var(--bed-cleaning)' },
    ].filter((l) => l.items.length > 0);
  }, [data]);

  const rotate = lanes.length > 1;
  useEffect(() => {
    if (!playing || !rotate) return;
    const id = setInterval(() => setCursor((c) => (c + 1) % lanes.length), intervalSec * 1000);
    return () => clearInterval(id);
  }, [playing, rotate, lanes.length, intervalSec]);

  useEffect(() => {
    if (cursor >= lanes.length) setCursor(0);
  }, [lanes.length, cursor]);

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    const h = () => setIsFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', h);
    return () => document.removeEventListener('fullscreenchange', h);
  }, []);

  const shown = rotate ? lanes.slice(cursor, cursor + 1) : lanes;

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('transport.board.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          <span>
            <b style={{ color: 'var(--bed-blocked)' }}>{data?.late.length ?? 0}</b>{' '}
            {t('transport.status.late')}
          </span>
          <span>
            <b style={{ color: 'var(--severity-warn)' }}>{data?.unscheduled.length ?? 0}</b>{' '}
            {t('transport.queue.unassigned')}
          </span>
          <span>
            <b style={{ color: 'var(--accent)' }}>{data?.scheduled.length ?? 0}</b>{' '}
            {t('transport.lane.scheduled')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-cleaning)' }}>{data?.en_route.length ?? 0}</b>{' '}
            {t('transport.status.en_route')}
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
          <button className="ghost" onClick={() => navigate('/transports/queue')}>
            {t('wall.exit')}
          </button>
        </div>

        <div className="wall-clock">
          {now.toLocaleTimeString(i18n.language, {
            hour: '2-digit',
            minute: '2-digit',
            second: '2-digit',
          })}
        </div>
      </header>

      {error && <div className="wall-error">{error}</div>}

      {shown.length === 0 && !error ? (
        <div className="wall-empty">{t('transport.board.empty')}</div>
      ) : (
        <div className="wall-body">
          {shown.map((lane) => (
            <section className="tp-lane" key={lane.key}>
              <div className="wall-unit-head">
                <h2 style={{ color: lane.color }}>{t(`transport.lane.${lane.key}`)}</h2>
                <span className="tally">
                  {t('transport.board.runCount', { count: lane.items.length })}
                </span>
              </div>
              <div className="tp-wall-list">
                {lane.items.map((r: TransportRequest) => (
                  <div className={`tp-wall-item${r.late ? ' overdue' : ''}`} key={r.id}>
                    <div className="tp-wall-top">
                      <span className="tp-wall-time">
                        {new Date(r.scheduled_at).toLocaleTimeString(undefined, {
                          hour: '2-digit',
                          minute: '2-digit',
                        })}
                      </span>
                      {r.late && (
                        <span className="tp-wall-late">
                          <Icon name="warn" size={16} />
                          {t('transport.queue.overdue', { minutes: Math.abs(r.minutes_to_pickup) })}
                        </span>
                      )}
                    </div>
                    <div className="tp-wall-patient">{r.patient_name}</div>
                    <div className="tp-wall-meta">
                      <span className="chip">{t(`transport.kind.${r.kind}`)}</span>
                      <span className="chip">
                        {r.from_unit ?? '—'} → {r.to_unit ?? r.destination ?? '—'}
                      </span>
                      {r.needs_wheelchair && (
                        <span className="chip">
                          <Icon name="wheelchair" size={13} />
                        </span>
                      )}
                      {r.companion_seats > 0 && (
                        <span className="chip companion">
                          <Icon name="family" size={13} /> {r.companion_seats}
                        </span>
                      )}
                      <span className={`chip${r.vehicle_label ? '' : ' unassigned'}`}>
                        {r.vehicle_label ?? t('transport.queue.noVehicle')}
                      </span>
                      {r.crew_name && <span className="chip">{r.crew_name}</span>}
                    </div>
                  </div>
                ))}
              </div>
            </section>
          ))}

          {(data?.vehicles.length ?? 0) > 0 && (
            <section className="plan-strip">
              <div className="plan-strip-head">{t('transport.board.fleet')}</div>
              <div className="plan-strip-items">
                {data!.vehicles.map((v) => (
                  <span className="chip plan-chip" key={v.id}>
                    <Icon name="transport" size={13} /> {v.label}{' '}
                    <em>
                      {v.seats} {t('transport.fleet.seats')} · {v.runs} {t('transport.fleet.runs')}
                    </em>
                  </span>
                ))}
              </div>
            </section>
          )}
        </div>
      )}

      {rotate && (
        <footer className="wall-footer">
          <div className="wall-dots">
            {lanes.map((l, i) => (
              <button
                key={l.key}
                className={`dot${i === cursor ? ' active' : ''}`}
                style={{ background: l.color }}
                onClick={() => {
                  setCursor(i);
                  setPlaying(false);
                }}
                title={t(`transport.lane.${l.key}`)}
                aria-label={t(`transport.lane.${l.key}`)}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${lanes.length}`}</div>
        </footer>
      )}
    </div>
  );
}
