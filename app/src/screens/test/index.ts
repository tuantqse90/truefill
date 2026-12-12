import { lazy } from 'react';
import { Route } from '../../router';

// The routes of this area. Each screen is loaded when it is first opened.
const routes: Route[] = [
  { path: 'bot/:file/report', screen: lazy(() => import('./Report')), nav: 'Bots', title: 'Report' },
  { path: 'bot/:file/replay', screen: lazy(() => import('./Replay')), nav: 'Bots', title: 'Replay' },
  { path: 'bot/:file/optimise', screen: lazy(() => import('./Optimise')), nav: 'Bots', title: 'Optimise' },
  { path: 'compare', screen: lazy(() => import('./Compare')), nav: 'Bots', title: 'Compare' },
];
export default routes;
