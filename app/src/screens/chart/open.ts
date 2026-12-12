// Opening a market on the chart: in the tab that is lit, or in a tab of its own.
import { Market } from '../../rpc';

export type ChartSet = { indicators: any[]; tabs: Market[]; bot: string | null };
const same = (a: Market, b: Market) => a.venue === b.venue && a.symbol === b.symbol;

/** The tabs as shown: the saved ones, with the market that is lit always among them. */
export function tabsOf(chart: ChartSet, cur: Market): Market[] {
  const t = (chart.tabs || []).filter((m) => m && m.venue && m.symbol);
  return t.some((m) => same(m, cur)) ? t.map((m) => (same(m, cur) ? cur : m)) : [cur, ...t];
}

/** The settings change that opens `m`: `replace` puts it in the lit tab, `tab` in a tab of its own (or lights the tab it already has). */
export function openMarket(chart: ChartSet, cur: Market, m: Market, how: 'replace' | 'tab'): Record<string, unknown> {
  const tabs = tabsOf(chart, cur), at = tabs.findIndex((x) => same(x, m));
  if (at >= 0) return { market: { ...tabs[at], tf: m.tf || tabs[at].tf }, chart: { tabs: tabs.map((x, i) => (i === at ? { ...x, tf: m.tf || x.tf } : x)) } };
  if (how === 'tab') return { market: m, chart: { tabs: [...tabs, m].slice(-8) } };
  return { market: m, chart: { tabs: tabs.map((x) => (same(x, cur) ? m : x)) } };
}

/** The settings change that closes a tab; the one beside it is lit when the lit one goes. */
export function closeTab(chart: ChartSet, cur: Market, m: Market): Record<string, unknown> {
  const tabs = tabsOf(chart, cur), at = tabs.findIndex((x) => same(x, m)), rest = tabs.filter((_, i) => i !== at);
  if (!rest.length) return {};
  return same(m, cur) ? { market: rest[Math.min(at, rest.length - 1)], chart: { tabs: rest } } : { chart: { tabs: rest } };
}
