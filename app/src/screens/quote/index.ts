import { lazy } from 'react';
import { Route } from '../../router';

// Paper market making: a quoting rule tested on a recorded order book, or quoting on the live book on paper.
const routes: Route[] = [
  { path: 'quote', screen: lazy(() => import('./Quote')), nav: 'Paper', title: 'Market making' },
  { path: 'quote/:id', screen: lazy(() => import('./Quote')), nav: 'Paper', title: 'Market making' },
];
export default routes;
