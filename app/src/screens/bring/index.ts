import { lazy } from 'react';
import { Route } from '../../router';

// A finished test of another tester, priced on the order book OKX publishes (`cmd/brought.rs`).
/** On since 0.1.6: its prices passed an independent check. It was off in 0.1.5, which priced orders at their bar's open that filled inside the bar.
 *  `scripts/screens.ts` reads this line, and so does the host when it is built (`cmd::bring_switch`): off, it refuses `bring.*`. */
export const BRING: boolean = true;
const routes: Route[] = !BRING ? [] : [
  { path: 'bring', screen: lazy(() => import('./Drop')), nav: 'Bots', title: 'Bring trades' },
  { path: 'bring/:id', screen: lazy(() => import('./Bring')), nav: 'Bots', title: 'Your trades, on the real book' },
  { path: 'bring/:id/beside', screen: lazy(() => import('./Beside')), nav: 'Bots', title: 'Two tests, trade by trade' },
];
export default routes;
