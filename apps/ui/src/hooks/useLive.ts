/**
 * Live event subscription.
 *
 * The board is shared across ward workstations, so a change made on one must
 * appear on the others without anyone pressing refresh. The server pushes every
 * mutation onto `/ws`; this hook opens that socket and hands each event to the
 * caller.
 *
 * It is built to survive a flaky LAN: the socket reconnects with a capped
 * exponential backoff, and on every (re)connect after the first it fires
 * `onReconnect` so the caller can refetch whatever it missed while it was
 * down. Callers keep a slow timer as a last-resort fallback — a socket can die
 * silently behind a proxy without ever firing `close` — but the WebSocket is
 * what makes updates feel instant.
 */
import { useEffect, useRef } from 'react';
import { getToken } from '../api';

export interface WsEvent {
  kind: string;
  payload: unknown;
}

export function useLive(onEvent: (ev: WsEvent) => void, onReconnect?: () => void) {
  // Hold the latest callbacks in refs so the effect can run once without
  // tearing down and reopening the socket every time a handler identity changes.
  const eventRef = useRef(onEvent);
  const reconnectRef = useRef(onReconnect);
  eventRef.current = onEvent;
  reconnectRef.current = onReconnect;

  useEffect(() => {
    // No point opening a socket before anyone is logged in.
    if (!getToken()) return;

    let ws: WebSocket | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let closed = false;
    let attempt = 0;
    let everConnected = false;

    const socketUrl = () => {
      const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      // Browsers cannot set an Authorization header on a WebSocket handshake,
      // so the server verifies the session token from the query string. The
      // server's access log carries the path only, never this query.
      const token = encodeURIComponent(getToken() ?? '');
      return `${proto}//${window.location.host}/ws?token=${token}`;
    };

    const scheduleReconnect = () => {
      if (closed) return;
      attempt += 1;
      // 0.5s, 1s, 2s ... capped at 30s so a long outage does not hammer the box.
      const delay = Math.min(30_000, 500 * 2 ** Math.min(attempt, 6));
      timer = setTimeout(connect, delay);
    };

    const connect = () => {
      if (closed) return;
      try {
        ws = new WebSocket(socketUrl());
      } catch {
        scheduleReconnect();
        return;
      }

      ws.onopen = () => {
        attempt = 0;
        if (everConnected) reconnectRef.current?.();
        everConnected = true;
      };

      ws.onmessage = (m) => {
        try {
          const ev = JSON.parse(String(m.data)) as WsEvent;
          if (ev && typeof ev.kind === 'string') eventRef.current(ev);
        } catch {
          // Ignore a frame we cannot parse rather than killing the stream.
        }
      };

      ws.onclose = () => {
        if (!closed) scheduleReconnect();
      };

      ws.onerror = () => {
        // onerror is always followed by onclose; close so the backoff runs once.
        ws?.close();
      };
    };

    connect();

    return () => {
      closed = true;
      if (timer) clearTimeout(timer);
      try {
        ws?.close();
      } catch {
        // already closing
      }
    };
  }, []);
}
