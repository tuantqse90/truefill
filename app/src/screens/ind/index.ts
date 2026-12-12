import { lazy } from 'react';
import { Route } from '../../router';

// The routes of this area. Each screen is loaded when it is first opened. `ind/own` stands before `ind/:id` so
// that "own" is never read as the name of an indicator.
const wall = lazy(() => import('./Wall'));
const routes: Route[] = [
  { path: 'ind', screen: wall, nav: 'Chart', title: 'Indicators' },
  { path: 'ind/own', screen: lazy(() => import('./Own')), nav: 'Chart', title: 'My own indicator' },
  { path: 'ind/:id', screen: wall, nav: 'Chart', title: 'Indicator settings' },
];
export default routes;
