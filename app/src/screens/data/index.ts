import { lazy } from 'react';
import { Route } from '../../router';

// The routes of this area. Each screen is loaded when it is first opened.
const routes: Route[] = [
  { path: 'data', screen: lazy(() => import('./Data')), nav: 'Data', title: 'Data' },
  { path: 'data/add', screen: lazy(() => import('./Add')), nav: 'Data', title: 'Add data' },
  { path: 'data/gap/:venue/:symbol/:tf', screen: lazy(() => import('./Gap')), nav: 'Data', title: 'Fix a gap' },
];
export default routes;
