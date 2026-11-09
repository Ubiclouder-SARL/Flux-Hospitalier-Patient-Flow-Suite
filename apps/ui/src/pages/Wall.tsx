/**
 * Wall / TV mode.
 *
 * A chrome-free, dark, high-contrast board meant to run full-screen on staff
 * wall displays. It reuses the same live cockpit feed and the same tiles as the
 * desk view — only the presentation changes: a dark palette, larger type for
 * distance reading, and an auto-rotation that walks the units so one screen can
 * cover the whole hospital. Because the displays are staff-only, the full
 * situation flags are shown without redaction.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import type { Bootstrap, Cockpit, CurrentUser } from '../types';
import { buildIconIndex } from '../iconIndex';
import { BedTile } from '../components/BedTile';
import { BrandMark, instanceLine } from '../components/BrandMark';

// Seconds each unit stays on screen before rotating.
const INTERVALS = [10, 15, 20, 30];

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
}

export function WallPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const [data, setData] = useState<Cockpit | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [unitIdx, setUnitIdx] = useState(0);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const index = useMemo(() => buildIconIndex(boot), [boot]);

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

  // Same live feed as the desk cockpit — the wall is never more than an event
  // behind the ward.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  const units = data?.boards ?? [];

  // Keep the cursor valid as the board grows or shrinks.
  useEffect(() => {
    if (unitIdx >= units.length) setUnitIdx(0);
  }, [units.length, unitIdx]);

  // Header clock.
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(id);
  }, []);

  // Auto-rotation through the units.
  useEffect(() => {
    if (!playing || units.length <= 1) return;
    const id = setInterval(() => {
      setUnitIdx((i) => (i + 1) % units.length);
    }, intervalSec * 1000);
    return () => clearInterval(id);
  }, [playing, units.length, intervalSec]);

  // Track fullscreen state so the button label stays honest.
  useEffect(() => {
    const h = () => setIsFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', h);
    return () => document.removeEventListener('fullscreenchange', h);
  }, []);

  const toggleFullscreen = useCallback(() => {
    if (!document.fullscreenElement) void document.documentElement.requestFullscreen?.();
    else void document.exitFullscreen?.();
  }, []);

  const unit = units[unitIdx];

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          {/* The product title leads; the hospital and the screen sit under
              it. BrandMark reads the branding store itself, so an admin's
              display name still wins over the record — the hospital row
              carries the legal name, which is not necessarily what a ward
              wants on a public wall. */}
          <BrandMark size="lg" fallbackTagline={instanceLine(boot.hospital?.name, t('wall.subtitle'))} />
        </div>

        <div className="wall-totals">
          <span>
            <b style={{ color: 'var(--bed-free)' }}>{data?.totals.free ?? 0}</b> {t('bed.free')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-occupied)' }}>{data?.totals.occupied ?? 0}</b>{' '}
            {t('bed.occupied')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-cleaning)' }}>{data?.totals.cleaning ?? 0}</b>{' '}
            {t('bed.cleaning')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-blocked)' }}>{data?.totals.blocked ?? 0}</b>{' '}
            {t('bed.blocked')}
          </span>
        </div>

        <div className="wall-controls">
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
          <button onClick={toggleFullscreen}>{isFs ? t('wall.exitFullscreen') : t('wall.fullscreen')}</button>
          <button className="ghost" onClick={() => navigate('/lits/cockpit')}>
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

      {unit ? (
        <div className="wall-body">
          <div className="wall-unit-head">
            <h2>{unit.name}</h2>
            <span className="code">{unit.code}</span>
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
                    <BedTile key={bed.bed_id} bed={bed} index={index} lang={i18n.language} />
                  ))}
                </div>
              </div>
            ))}
          </div>
        </div>
      ) : (
        !error && <div className="wall-empty">{t('common.loading')}</div>
      )}

      <footer className="wall-footer">
        <div className="wall-dots">
          {units.map((u, i) => (
            <button
              key={u.unit_id}
              className={`dot${i === unitIdx ? ' active' : ''}`}
              onClick={() => {
                setUnitIdx(i);
                setPlaying(false);
              }}
              title={u.name}
              aria-label={u.name}
            />
          ))}
        </div>
        <div className="wall-progress">
          {units.length > 0 ? `${unitIdx + 1} / ${units.length}` : ''}
        </div>
      </footer>
    </div>
  );
}
