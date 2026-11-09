/**
 * Catering wall.
 *
 * What the kitchen and the ward runners need from across the room: how many
 * trays, for which ward, for which meal, and whether they are cooked yet. So
 * the tray count is the typography and everything else is annotation.
 *
 * It rotates over meals rather than units, because the kitchen works by meal —
 * the whole room is on lunch at once — and a runner deciding what to take
 * upstairs cares about the meal in front of them.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { MEALS, defaultMeal, hospitalClock } from './shared';
import type { Bootstrap, KitchenUnit } from '../../types';

const INTERVALS = [10, 15, 20, 30];

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function MealBoardPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const tz = boot.hospital?.timezone;
  const [lines, setLines] = useState<KitchenUnit[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(() => {
    const h = hospitalClock(tz).hour;
    return Math.max(0, MEALS.indexOf(defaultMeal(h)));
  });
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      setLines(await api.repas.kitchen({}));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'repas', () => void load(), ['bed.']), () => void load());

  // Only meals with something to cook get a slide; an empty breakfast at 11:00
  // should not take up the wall.
  const slides = useMemo(
    () =>
      MEALS.map((m) => ({
        meal: m,
        units: lines
          .filter((l) => l.meal === m)
          .sort((a, b) => b.trays - a.trays || a.name.localeCompare(b.name)),
      })).filter((s) => s.units.length > 0),
    [lines],
  );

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
  const totalTrays = lines.reduce((n, l) => n + l.trays, 0);
  const totalPending = lines.reduce((n, l) => n + l.pending, 0);

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('meal.board.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          <span>
            <b style={{ color: 'var(--accent)' }}>{totalTrays}</b> {t('meal.kitchen.trays')}
          </span>
          <span>
            <b style={{ color: 'var(--severity-warn)' }}>{totalPending}</b> {t('meal.kitchen.toCook')}
          </span>
          <span>
            <b style={{ color: 'var(--bed-free)' }}>
              {lines.reduce((n, l) => n + l.prepared, 0)}
            </b>{' '}
            {t('meal.kitchen.ready')}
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
          <button className="ghost" onClick={() => navigate('/repas/kitchen')}>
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

      {!slide && !error ? (
        <div className="wall-empty">{t('meal.board.empty')}</div>
      ) : (
        <div className="wall-body">
          <section className="meal-slide">
            <div className="wall-unit-head">
              <h2>{t(`meal.meal.${slide.meal}`)}</h2>
              <span className="tally">
                {t('meal.board.trayCount', {
                  count: slide.units.reduce((n, u) => n + u.trays, 0),
                })}
              </span>
            </div>

            <div className="meal-wall-grid">
              {slide.units.map((u) => (
                <div className={`meal-wall-unit${u.pending > 0 ? ' cooking' : ' ready'}`} key={`${u.unit_id}-${u.meal}`}>
                  <div className="meal-wall-name">{u.name || t('meal.kitchen.unassignedUnit')}</div>
                  <div className="meal-wall-trays">{u.trays}</div>
                  <div className="meal-wall-split">
                    {t('meal.kitchen.split', { pending: u.pending, prepared: u.prepared })}
                  </div>
                  <div className="meal-wall-options">
                    {u.options.map((o) => (
                      <span className="chip" key={o.code}>
                        {o.code} <b>{o.count}</b>
                      </span>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </section>
        </div>
      )}

      {rotate && (
        <footer className="wall-footer">
          <div className="wall-dots">
            {slides.map((s, i) => (
              <button
                key={s.meal}
                className={`dot${i === cursor ? ' active' : ''}`}
                onClick={() => {
                  setCursor(i);
                  setPlaying(false);
                }}
                title={t(`meal.meal.${s.meal}`)}
                aria-label={t(`meal.meal.${s.meal}`)}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${slides.length}`}</div>
        </footer>
      )}
    </div>
  );
}
