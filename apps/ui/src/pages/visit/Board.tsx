/**
 * Visites wall.
 *
 * The lobby screen answers the two questions a waiting room actually asks
 * out loud — *can I go in yet* and *how long has that family been in there*
 * — so the doors come first and the clock on each party comes second.
 *
 * Rotation is by what someone in the room would ask for. A slide with
 * nothing on it does not get a turn, because a blank slide on a loop reads
 * as a broken screen whether or not it is one.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { timeInZone } from '../../hospitalTime';
import type { Bootstrap, Lobby } from '../../types';

const INTERVALS = [10, 15, 20, 30];

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function VisitBoardPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const navigate = useNavigate();
  const [lobby, setLobby] = useState<Lobby | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      setLobby(await api.visites.lobby());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'visites', () => void load(), ['bed.']), () => void load());

  const present = lobby?.present ?? [];
  const expected = lobby?.expected ?? [];
  const units = lobby?.units ?? [];
  const openUnits = units.filter((u) => u.open);
  const totalInside = present.reduce((n, v) => n + v.party_size, 0);

  const slides = useMemo(() => {
    const out: { key: string; color: string }[] = [];
    if (units.length > 0) out.push({ key: 'doors', color: 'var(--accent)' });
    if (present.length > 0) out.push({ key: 'inside', color: 'var(--bed-cleaning)' });
    if (expected.length > 0) out.push({ key: 'expected', color: 'var(--bed-reserved)' });
    return out;
  }, [units.length, present.length, expected.length]);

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

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('visit.board.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          <span>
            <b style={{ color: 'var(--bed-cleaning)' }}>{totalInside}</b> {t('visit.lobby.inside')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-reserved)' }}>{expected.length}</b> {t('visit.lobby.expected')}
          </span>
          <span>
            <b style={{ color: openUnits.length > 0 ? 'var(--bed-free)' : 'var(--severity-block)' }}>
              {openUnits.length}
            </b>{' '}
            / {units.length} {t('visit.lobby.unitsOpen')}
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
          <button className="ghost" onClick={() => navigate('/visites/lobby')}>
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
        <div className="wall-empty">{t('visit.board.empty')}</div>
      ) : (
        <div className="wall-body">
          {slide?.key === 'doors' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--accent)' }}>{t('visit.lobby.doorStatus')}</h2>
                <span className="tally">
                  {t('visit.board.openCount', { open: openUnits.length, total: units.length })}
                </span>
              </div>
              <div className="door-wall-grid">
                {units.map((u) => (
                  <div key={u.unit_id} className={`door-wall-tile${u.open ? ' open' : ' closed'}`}>
                    <div className="door-wall-name">{u.name}</div>
                    <div className="door-wall-state">
                      {u.open ? t('visit.open') : t('visit.closed')}
                    </div>
                    <div className="door-wall-count">
                      {t('visit.lobby.insideCount', { count: u.visitors_inside })}
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}

          {slide?.key === 'inside' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--bed-cleaning)' }}>{t('visit.lobby.insideNow')}</h2>
                <span className="tally">
                  {t('visit.lobby.partyCount', { count: present.length })}
                </span>
              </div>
              <div className="tp-wall-list">
                {present.map((v) => (
                  <div
                    className={`tp-wall-item${v.minutes_present > 120 ? ' overdue' : ''}`}
                    key={v.id}
                  >
                    <div className="tp-wall-top">
                      <span className="tp-wall-time">
                        {v.arrived_at ? timeInZone(v.arrived_at, tz) : '—'}
                      </span>
                      <span
                        className={`visit-wall-duration${v.minutes_present > 120 ? ' long' : ''}`}
                      >
                        {t('visit.lobby.minutesInside', { minutes: v.minutes_present })}
                      </span>
                    </div>
                    <div className="tp-wall-patient">{v.visitor_name}</div>
                    <div className="tp-wall-meta">
                      {v.visitor_relation && <span className="chip">{v.visitor_relation}</span>}
                      {v.party_size > 1 && (
                        <span className="chip companion">
                          <Icon name="family" size={13} /> {v.party_size}
                        </span>
                      )}
                      <span className="chip badge">{v.badge_code}</span>
                      <span className="chip">
                        {v.patient_name} · {[v.unit_name, v.room_label].filter(Boolean).join(' · ')}
                      </span>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}

          {slide?.key === 'expected' && (
            <section className="tp-lane">
              <div className="wall-unit-head">
                <h2 style={{ color: 'var(--bed-reserved)' }}>{t('visit.lobby.expectedToday')}</h2>
                <span className="tally">
                  {t('visit.lobby.partyCount', { count: expected.length })}
                </span>
              </div>
              <div className="tp-wall-list">
                {expected.map((v) => (
                  <div className="tp-wall-item" key={v.id}>
                    <div className="tp-wall-top">
                      <span className="tp-wall-time">
                        {v.scheduled_at ? timeInZone(v.scheduled_at, tz) : '—'}
                      </span>
                    </div>
                    <div className="tp-wall-patient">{v.visitor_name}</div>
                    <div className="tp-wall-meta">
                      {v.visitor_relation && <span className="chip">{v.visitor_relation}</span>}
                      {v.party_size > 1 && (
                        <span className="chip companion">
                          <Icon name="family" size={13} /> {v.party_size}
                        </span>
                      )}
                      <span className="chip">
                        {v.patient_name} · {[v.unit_name, v.room_label].filter(Boolean).join(' · ')}
                      </span>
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
                title={t(`visit.board.${s.key}`)}
                aria-label={t(`visit.board.${s.key}`)}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${slides.length}`}</div>
        </footer>
      )}
    </div>
  );
}
