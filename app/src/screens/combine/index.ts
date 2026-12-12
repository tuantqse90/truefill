import { lazy } from 'react';
import { Route } from '../../router';

// The routes of this area: five ways to combine indicators. `combine/bot` is the Rules screen with the sheet
// that turns the rules into a bot open over it. Each screen is loaded when it is first opened.
const rules = lazy(() => import('./Rules'));
const routes: Route[] = [
  { path: 'combine', screen: rules, nav: 'Chart', title: 'Combine' },
  { path: 'combine/bot', screen: rules, nav: 'Chart', title: 'Make it a bot' },
  { path: 'combine/sets', screen: lazy(() => import('./Sets')), nav: 'Chart', title: 'Ready made' },
  { path: 'combine/pairs', screen: lazy(() => import('./Pairs')), nav: 'Chart', title: 'Pairs' },
  { path: 'combine/vote', screen: lazy(() => import('./Vote')), nav: 'Chart', title: 'Vote' },
  { path: 'combine/stacked', screen: lazy(() => import('./Stacked')), nav: 'Chart', title: 'Stacked' },
];
export default routes;
