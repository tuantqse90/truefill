import { lazy } from 'react';
import { Route } from '../../router';

// The start screens: full window, no top bar.
const routes: Route[] = [
  { path: 'setup', screen: lazy(() => import('./Setup')), bare: true, title: 'Set up' },
];
export default routes;
