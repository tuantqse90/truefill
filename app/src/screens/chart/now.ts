// The one price the Chart gives a market: the large figure and the row between the two sides of the depth panel both show it.
// `bun scripts/price_check.ts` goes through the cases.

type Level = { price: number };
export type Heard = { state: string; bids: Level[]; asks: Level[]; mid: number | null; spread: number | null; trades: Level[] };
/** `why` says what stands there when it is not the middle of the book; `price` null = there is none to show. */
export type Now = { price: number | null; why: string | null };

/** The middle of a book is a price only while its two sides stand near each other. With one side all but empty it is halfway to an
 *  order nobody trades at. This is the widest spread, as a share of the middle, at which it still counts. */
export const WIDE = 0.02;

/** What a venue's list says a market last traded at. Hyperliquid's list has the middle of the book there (crates/data/src/hyperliquid.rs),
 *  which is no help just when the middle is wrong. */
export const lastOf = (venue: string, listed: number | null | undefined): number | null => (venue === 'hyperliquid' || !listed || !(listed > 0) ? null : listed);

/** The price beside this book: its middle, else the newest trade heard, else the list's last price, else none.
 *  null = the book has nothing to say (connecting, offline, stopped), and the list's price stands as it is. */
export function nowOf(b: Heard, last: number | null): Now | null {
  if ((b.state !== 'live' && b.state !== 'quiet') || !(b.bids.length || b.asks.length)) return null;
  if (b.mid !== null && b.spread !== null && b.spread <= WIDE * b.mid) return { price: b.mid, why: null };
  const book = b.bids.length && b.asks.length ? 'the two sides of the order book are far apart' : 'one side of the order book is empty';
  const price = b.trades[0]?.price ?? last;
  return { price, why: price === null ? `No price: ${book}, and no trade was heard yet` : `The last price: ${book}` };
}
