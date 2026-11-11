/**
 * Housekeeping wall board.
 *
 * The dark, high-contrast version of the per-unit counts, for a staff display
 * outside the soiled-utility room. Rotation works the same way as the bed
 * wall's: one screen walks every unit so a hospital with one TV still sees the
 * whole building.
 *
 * What matters on this board is *where the backlog is*, so the counts are the
 * typography — a big number per state, per unit — and a unit with nothing
 * outstanding drops to the bottom rather than taking up space at eye level.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import type { Bootstrap, HkUnitBoard } from '../../types';

const INTERVALS = [10, 15, 20, 30];

const COLUMNS = [
  { key: 'dirty', color: 'var(--bed-blocked)' },
  { key: 'in_progress', color: 'var(--accent)' },
  { key: 'awaiting_inspection', color: 'var(--bed-reserved)' },
  { key: 'released', color: 'var(--bed-free)' },
] as const;

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function HkBoardPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const [rows, setRows] = useState<HkUnitBoard[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      const data = await api.hygiene.board();
      // A unit with nothing outstanding is not news; keep the ones that are up.
      data.sort((a, b) => backlog(b) - backlog(a) || a.name.localeCompare(b.name));
      setRows(data);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'hygiene', () => void load(), ['bed.']), () => void load());

  // Rotation only earns its keep when there is more than one unit to show.
  const rotate = rows.length > 1;

  useEffect(() => {
    if (!playing || !rotate) return;
    const id = setInterval(() => setCursor((c) => (c + 1) % rows.length), intervalSec * 1000);
    return () => clearInterval(id);
  }, [playing, rotate, rows.length, intervalSec]);

  useEffect(() => {
    if (cursor >= rows.length) setCursor(0);
  }, [rows.length, cursor]);

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    const h = () => setIsFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', h);
    return () => document.removeEventListener('fullscreenchange', h);
  }, []);

  const totals = useMemo(() => {
    const acc: Record<string, number> = {
      dirty: 0,
      in_progress: 0,
      awaiting_inspection: 0,
      released: 0,
    };
    for (const r of rows) for (const c of COLUMNS) acc[c.key] += r[c.key];
    return acc;
  }, [rows]);

  // Rotating: one unit large. Not rotating: every unit on one screen.
  const shown = rotate ? rows.slice(cursor, cursor + 1) : rows;

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('hk.board.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          {COLUMNS.map((c) => (
            <span key={c.key}>
              <b style={{ color: c.color }}>{totals[c.key]}</b> {t(`hk.board.${c.key}`)}
            </span>
          ))}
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
          <button className="ghost" onClick={() => navigate('/hygiene/rounds')}>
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
        <div className="wall-empty">{t('hk.board.empty')}</div>
      ) : (
        <div className="wall-body">
          {shown.map((u) => (
            <div className="hk-unit" key={u.unit_id}>
              <div className="wall-unit-head">
                <h2>{u.name}</h2>
                <span className="tally">
                  {t('hk.board.backlog', { count: backlog(u) })}
                </span>
              </div>
              <div className="hk-cols">
                {COLUMNS.map((c) => (
                  <div className={`hk-cell ${c.key}`} key={c.key}>
                    <b style={{ color: c.color }}>{u[c.key]}</b>
                    <span>{t(`hk.board.${c.key}`)}</span>
                  </div>
                ))}
              </div>
            </div>
          ))}
        </div>
      )}

      {rotate && (
        <footer className="wall-footer">
          <div className="wall-dots">
            {rows.map((u, i) => (
              <button
                key={u.unit_id}
                className={`dot${i === cursor ? ' active' : ''}`}
                onClick={() => {
                  setCursor(i);
                  setPlaying(false);
                }}
                title={u.name}
                aria-label={u.name}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${rows.length}`}</div>
        </footer>
      )}
    </div>
  );
}

/**
 * What a unit still owes.
 *
 * `released` is excluded because that work is signed for and the bed is back
 * in the pool. The other three are all unfinished: a cleaned room still has
 * its lock on and nobody has signed for it, which is the exact moment a
 * supervisor can act on.
 */
function backlog(u: HkUnitBoard): number {
  return u.dirty + u.in_progress + u.awaiting_inspection;
}
