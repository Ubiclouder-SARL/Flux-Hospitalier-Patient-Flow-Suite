import React from 'react';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import i18n from './i18n';
import { App } from './App';
import { api } from './api';
import { loadBranding } from './theme';
import './styles.css';
import './print.css';

// Applied before the app mounts and before anyone has a token: the login
// screen belongs to the hospital too.
void loadBranding(() => api.branding());

createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <I18nextProvider i18n={i18n}>
      <App />
    </I18nextProvider>
  </React.StrictMode>,
);
