import { lazy } from 'react';
import { Route } from '../../router';

// The routes of this area. Each screen is loaded when it is first opened.
const routes: Route[] = [
  { path: 'bots', screen: lazy(() => import('./Bots')), nav: 'Bots', title: 'Bots' },
  { path: 'bots/new', screen: lazy(() => import('./NewBot')), nav: 'Bots', title: 'New bot' },
  { path: 'bot/:file/code', screen: lazy(() => import('./Code')), nav: 'Bots', title: 'Code' },
];
export default routes;
