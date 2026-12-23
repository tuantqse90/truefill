import { lazy } from 'react';
import { Route } from '../../router';

// A finished test of another tester, priced on the order book OKX publishes (`cmd/brought.rs`).
/** Off: it priced orders at their bar's open that filled inside the bar. On again once its prices pass an independent check.
 *  `scripts/screens.ts` reads this line, and so does the host when it is built (`cmd::bring_switch`): off, it refuses `bring.*`. */
export const BRING: boolean = false;
const routes: Route[] = !BRING ? [] : [
  { path: 'bring', screen: lazy(() => import('./Drop')), nav: 'Bots', title: 'Bring trades' },
  { path: 'bring/:id', screen: lazy(() => import('./Bring')), nav: 'Bots', title: 'Your trades, on the real book' },
];
export default routes;
