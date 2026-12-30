/**
 * Live event subscription.
 *
 * The board is shared across ward workstations, so a change made on one must
 * appear on the others without anyone pressing refresh. The server pushes every
 * mutation onto `/ws`; this hook opens that socket and hands each event to the
 * caller.
 *
 * The socket authenticates with a single-use ticket minted over the ordinary
 * authenticated API, because a WebSocket handshake cannot carry an
 * `Authorization` header and the session token must not go into a URL.
 *
 * It is built to survive a flaky LAN: the socket reconnects with a capped
 * exponential backoff, and on every (re)connect after the first it fires
 * `onReconnect` so the caller can refetch whatever it missed while it was
 * down. Callers keep a slow timer as a last-resort fallback — a socket can die
 * silently behind a proxy without ever firing `close` — but the WebSocket is
 * what makes updates feel instant.
 */
import { useEffect, useRef } from 'react';
import { api, getCsrf } from '../api';
import { apiPath } from '../tenant';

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
    // No point opening a socket before anyone is logged in. The CSRF token is
    // what the app holds as proof of a session; the session itself is a cookie
    // script cannot see.
    if (!getCsrf()) return;

    let ws: WebSocket | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let closed = false;
    let attempt = 0;
    let everConnected = false;

    const scheduleReconnect = () => {
      if (closed) return;
      attempt += 1;
      // 0.5s, 1s, 2s ... capped at 30s so a long outage does not hammer the box.
      const delay = Math.min(30_000, 500 * 2 ** Math.min(attempt, 6));
      timer = setTimeout(connect, delay);
    };

    const connect = async () => {
      if (closed) return;

      // The socket cannot carry the bearer header, so it dials with a ticket
      // minted just now. Never the session token: the URL is logged by proxies
      // and kept in browser history, and the token is good for hours.
      let ticket: string;
      try {
        ticket = (await api.wsTicket()).ticket;
      } catch {
        // A 401 has already cleared the stored CSRF token, so there is nothing
        // to reconnect to — retrying would just be noise against a logged-out
        // app.
        if (!getCsrf()) return;
        scheduleReconnect();
        return;
      }
      if (closed) return;

      const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      // On a hosted tenant the socket lives behind the same prefix as the API
      // (`/t/<slug>/ws`), so both are routed to that tenant's own hub.
      const url = `${proto}//${window.location.host}${apiPath('/ws')}?ticket=${encodeURIComponent(ticket)}`;
      try {
        ws = new WebSocket(url);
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

    void connect();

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
