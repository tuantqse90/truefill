import { lazy } from 'react';
import { Route } from '../../router';

// The routes of this area. Each screen is loaded when it is first opened.
const routes: Route[] = [
  { path: 'bot/:file/paper', screen: lazy(() => import('./Start')), nav: 'Bots', title: 'Run on paper' },
  { path: 'paper', screen: lazy(() => import('./Account')), nav: 'Paper', title: 'Paper' },
  { path: 'paper/:id', screen: lazy(() => import('./Bot')), nav: 'Paper', title: 'Paper bot' },
];
export default routes;
