import { lazy } from 'react';
import { Route } from '../../router';

// The start screens: full window, no top bar. Each of them offers a way on without an account.
const routes: Route[] = [
  { path: 'welcome', screen: lazy(() => import('./Welcome')), bare: true, title: 'Welcome' },
  { path: 'signup', screen: lazy(() => import('./SignUp')), bare: true, title: 'Create account' },
  { path: 'recovery', screen: lazy(() => import('./Recovery')), bare: true, title: 'Recovery key' },
  { path: 'signin', screen: lazy(() => import('./SignIn')), bare: true, title: 'Sign in' },
  { path: 'setup', screen: lazy(() => import('./Setup')), bare: true, title: 'Set up' },
];
export default routes;
