// The price the Chart shows beside a thin order book (app/src/screens/chart/now.ts). No app, no browser: `bun scripts/price_check.ts`.
// A step of check_all.sh.
import { Heard, lastOf, nowOf } from '../app/src/screens/chart/now';

let bad = 0;
const at = (...p: number[]) => p.map((price) => ({ price }));
const book = (bids: number[], asks: number[], trades: number[] = [], state = 'live'): Heard => {
  const two = bids.length && asks.length;
  return { state, bids: at(...bids), asks: at(...asks), mid: two ? (bids[0] + asks[0]) / 2 : null, spread: two ? asks[0] - bids[0] : null, trades: at(...trades) };
};
const is = (what: string, b: Heard, last: number | null, price: number | null | 'list', why: RegExp | null = null) => {
  const n = nowOf(b, last), ok = price === 'list' ? n === null : !!n && n.price === price && (why ? why.test(n.why || '') : n.why === null);
  if (!ok) { bad++; console.log('FAILED', what, JSON.stringify(n)); }
};

is('a whole book: its middle', book([99], [101], [50]), 60, 100);
is('a quiet book keeps its middle', book([99], [101], [50], 'quiet'), 60, 100);
is('the asks far away: the newest trade', book([0.0086], [0.0203], [0.0087, 0.0085]), 0.0088, 0.0087, /^The last price: .*far apart$/);
is('far apart, no trade heard: the last price of the list', book([157.78], [100000]), 157.88, 157.88, /^The last price/);
is('far apart, no trade heard, a list without a last price: none', book([157.78], [100000]), lastOf('hyperliquid', 50078.89), null, /^No price: .*far apart, and no trade was heard yet$/);
is('no asks: the newest trade', book([99], [], [98]), null, 98, /^The last price: one side of the order book is empty$/);
is('no bids, nothing heard', book([], [101]), null, null, /^No price: one side of the order book is empty/);
is('connecting: the list stands', book([], [], [], 'connecting'), 60, 'list');
is('live before the first book: the list stands', book([], [], [98]), 60, 'list');
is('offline: the list stands', book([99], [101], [98], 'offline'), 60, 'list');
is('stopped: the list stands', book([99], [101], [98], 'stopped'), 60, 'list');
for (const [v, x, y] of [['kuru', 0.0087, 0.0087], ['lighter', 0, null], ['binance', NaN, null], ['okx', null, null], ['hyperliquid', 60, null]] as [string, number | null, number | null][])
  if (lastOf(v, x) !== y) { bad++; console.log('FAILED the last price of a list', v, x, lastOf(v, x)); }

console.log(bad ? `${bad} FAILED` : 'the price beside a thin book: 16 cases hold');
process.exit(bad ? 1 : 0);
