/**
 * Plan blanc wall board.
 *
 * A screen in a corridor that answers one question at a distance: is the
 * surge on, and how big is it here. So the activation state is the largest
 * thing on the page — bigger than any count — because "nothing is running"
 * is itself the answer, and a blank dark screen does not say that.
 *
 * Per unit it shows the surge against the ward's own size rather than the
 * surge alone. Twelve surge beds in an 18-bed ward reads differently when
 * the 18 is next to it, and the person walking past needs to read it
 * differently.
 *
 * Rotation follows the bed wall: one unit large per screen so a hospital
 * with a single display still walks the whole building.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import type { Bootstrap, PbActivation, PbCapacity } from '../../types';

interface Props {
  boot: Bootstrap;
}

const INTERVALS = [10, 15, 20, 30];

const CELLS = [
  { key: 'surge_free', color: 'var(--bed-free)' },
  { key: 'surge_occupied', color: 'var(--bed-occupied)' },
  { key: 'surge_unavailable', color: 'var(--bed-blocked)' },
] as const;

export function PbWallPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const [activation, setActivation] = useState<PbActivation | null>(null);
  const [data, setData] = useState<PbCapacity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      const a = await api.planblanc.current();
      setActivation(a);
      if (a) setData(await api.planblanc.capacity(a.id));
      else setData(null);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['bed.', 'recall.']), () => void load());

  // A unit that has no surge and no target is not part of the story; showing
  // it would push the ones that are off the bottom of the screen.
  const rows = useMemo(
    () =>
      (data?.units ?? [])
        .filter((u) => u.surge_total > 0 || u.target_free > 0 || u.target_take > 0)
        .sort(
          (a, b) =>
            b.surge_total - a.surge_total ||
            b.target_free + b.target_take - (a.target_free + a.target_take) ||
            a.unit_name.localeCompare(b.unit_name),
        ),
    [data],
  );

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
      surge_free: 0,
      surge_occupied: 0,
      surge_unavailable: 0,
    };
    for (const r of rows) for (const c of CELLS) acc[c.key] += r[c.key];
    return acc;
  }, [rows]);

  const shown = rotate ? rows.slice(cursor, cursor + 1) : rows;

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('pb.wall.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          {activation ? (
            <>
              <span>
                <b style={{ color: 'var(--bed-occupied)' }}>{t('pb.status.active')}</b>{' '}
                {activation.trigger_reason}
              </span>
              {CELLS.map((c) => (
                <span key={c.key}>
                  <b style={{ color: c.color }}>{totals[c.key]}</b> {t(`pb.wall.${c.key}`)}
                </span>
              ))}
            </>
          ) : (
            <span>
              <b style={{ color: 'var(--bed-free)' }}>{t('pb.status.none')}</b>
            </span>
          )}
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
          <button className="ghost" onClick={() => navigate('/plan-blanc/declenchement')}>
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

      {!activation ? (
        <div className="wall-empty">{t('pb.wall.noActivation')}</div>
      ) : shown.length === 0 && !error ? (
        <div className="wall-empty">{t('pb.wall.noSurge')}</div>
      ) : (
        <div className="wall-body">
          {shown.map((u) => (
            <div className="hk-unit" key={u.unit_id}>
              <div className="wall-unit-head">
                <h2>{u.unit_name}</h2>
                <span className="tally">
                  {t('pb.wall.ofWard', { surge: u.surge_total, ward: u.unit_beds })}
                </span>
              </div>
              <div className="hk-cols">
                {CELLS.map((c) => (
                  <div className={`hk-cell ${c.key}`} key={c.key}>
                    <b style={{ color: c.color }}>{u[c.key]}</b>
                    <span>{t(`pb.wall.${c.key}`)}</span>
                  </div>
                ))}
                {(u.target_free > 0 || u.target_take > 0) && (
                  <div className="hk-cell target">
                    <b>
                      {u.target_free} / {u.target_take}
                    </b>
                    <span>{t('pb.wall.target')}</span>
                  </div>
                )}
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
                title={u.unit_name}
                aria-label={u.unit_name}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${rows.length}`}</div>
        </footer>
      )}
    </div>
  );
}
