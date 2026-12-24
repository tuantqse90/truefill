import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './theme.css';
import { App } from './app';
import { Fault } from './ui/Fault';
import { did } from './ui/report';

// Names of bots, markets and files are typed here, not sentences: macOS must not put its own word in their place.
document.addEventListener('focusin', (e) => {
  const el = e.target as HTMLElement;
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) { el.setAttribute('autocorrect', 'off'); if (!el.hasAttribute('autocapitalize')) el.setAttribute('autocapitalize', 'off'); el.spellcheck = false; }
});

// what nothing catches does not stop a screen: it is one line of the next error report
window.addEventListener('error', (e) => { if (e.error) did.uncaught(e.error); });
window.addEventListener('unhandledrejection', (e) => did.uncaught(e.reason));

// the top bar or an overlay that stops: the window says so and starts again, instead of going black
createRoot(document.getElementById('root')!).render(<StrictMode><Fault whole><App /></Fault></StrictMode>);
