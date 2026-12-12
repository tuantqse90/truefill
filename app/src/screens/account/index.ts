import { lazy } from 'react';
import { Route } from '../../router';

// Account and Settings: reached from the person's name in the top bar and from search. Both work signed out.
const routes: Route[] = [
  { path: 'account', screen: lazy(() => import('./Account')), title: 'Account' },
  { path: 'account/delete', screen: lazy(() => import('./Delete')), title: 'Delete account' },
  { path: 'settings', screen: lazy(() => import('./Settings')), title: 'Settings' },
];
export default routes;
