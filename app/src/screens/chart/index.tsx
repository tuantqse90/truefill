import { lazy } from 'react';
import { Route } from '../../router';

const routes: Route[] = [
  { path: '', screen: lazy(() => import('./Main')), nav: 'Chart', title: 'Chart' },
  { path: 'chart', screen: lazy(() => import('./Main')), nav: 'Chart', title: 'Chart' },
];
export default routes;

export { Overlays } from './Overlays';
