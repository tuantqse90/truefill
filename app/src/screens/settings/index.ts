import { lazy } from 'react';
import { Route } from '../../router';

// Settings and Your files: reached from the gear in the top bar and from search.
const routes: Route[] = [
  { path: 'settings', screen: lazy(() => import('./Settings')), title: 'Settings' },
  { path: 'files', screen: lazy(() => import('./Files')), title: 'Your files' },
];
export default routes;
