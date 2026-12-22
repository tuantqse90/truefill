# True fill against real orders

The README says it plainly: "True fill has not been compared with a real executed order." This is the plan to do
it, with the marks written down and committed on 22 Dec 2026, before the first order. They do not move afterwards:
a result that misses them is published as a miss.

## The orders

About 20 small orders, placed by hand by the owner from a fresh wallet. Truefill never signs or sends anything.

| Venue | Orders | Sizes | What it tests |
|---|---|---|---|
| Kuru on Monad, MON/USDC and WETH/USDC | 10 taker orders, 5 round trips (a buy, then a sale) | $50, $100, $250, $500 | The book: a thin book, so these orders take several levels |
| One order book perps venue (Hyperliquid first; Lighter or OKX) | 6 taker orders, 3 round trips, 1x | $50 to $200 | The delay between the order and the venue acting |
| The same venue | 4 limit orders resting at the best bid or ask, cancelled after 10 minutes | $50 | The place in the queue: when a resting order fills |

- At least 5 minutes between two orders on one market, and the two Kuru markets in turn, so the book has filled
  again and makers have moved their quotes before the next order meets it.
- Kuru: funds deposited into Kuru's account contract first; every order is a market order on one market's own
  page (one book, with a slippage limit), never the swap page, which can route through other pools.
- Nothing is held overnight. About $700 is tied up for an afternoon; the expected cost (spread and fees) is under
  $15, the worst case about $30.

## How each order is priced

- **The real price**: the average price of what it filled, before the fee. Kuru: read from the transaction's own
  logs on the chain. The perps venue: its own trade history (price, size, fee, time).
- **True fill**: the same order (side and coins) priced by Truefill on the book recorded just before it, with no
  delay, because the venue's own record says when it acted. Kuru: the book rebuilt from the chain up to the end
  of the block before the order. The perps venue: Truefill's recording of its public stream, running from two
  minutes before the first order to two minutes after the last.
- **The candle price**: the last public trade before the order, the price a test on one minute candles sees. It is
  the kindest candle there is (no bar to wait for, the price of the very moment before), so true fill is measured
  against the best a candle test could do, not against a straw man.
- Each order meets the book as it really was, which already holds the marks of the earlier orders. So a sale
  priced right after a buy is compared on the same book the venue saw, and stands on its own.

`cargo run --release -p truefill-host --example proof -- real --orders orders.txt --out real.json` prints the
table (Kuru so far: `kuru,<transaction hash>` a line).

## When an order counts

- Kuru: only the market, its base token, wrapped MON, USDC, Kuru's account contract and withdrawal limiter, and the
  sender wrote logs in the transaction (anything else means a router or another pool took part), and no other
  transaction touched that market earlier in the same block.
- The perps venue: the recording has no hole around the order.
- An order that does not count is still shown, with the reason. If fewer than 12 taker orders count, the test is
  done again; it is not called a pass.

## The marks

- **Taker orders**: on at least 13 of the 16, true fill is closer to the real price than the candle price.
  The median gap between true fill and the real price, in bps, is published beside it.
- **Limit orders**: whether each one filled or not is as predicted on at least 3 of the 4. For each one that
  filled in both, the predicted time is within 30 seconds of the real fill, or within a quarter of the real wait
  if that is longer, on all but at most one.

## What is published, whatever the result

- The whole table, every order: venue, market, side, size, time, real price, true fill price, candle price, the
  gaps, and for the limits filled or not and the times. Kuru rows link their transactions.
- In this repository: the table and its reading go into `docs/proof-2026-12.md`, and the README's line becomes
  the result in one sentence.
- If a mark is missed: which part was off (the delay, the book or the queue) and by how much, and the True fill
  screen carries a one line note of that gap until a release fixes it. The result is never taken down.

## Dry run

Before any of the owner's money: the same path on other people's public Kuru trades that touched one book,
read from the chain (22 Dec 2026: 18 such trades in the last 60,000 blocks, 8 MON and 10 WETH), run on 22 Dec 2026
with the code of Truefill 0.1.4. Nobody's money moved for it.

The first run found a mistake, and this is the second one, after the fix: the whole book a recording holds at every
minute mark already had the next change of the book in it. Two rows moved: 8 (3.47 bps before, 0.00 now) and 9
(0.00 before, 2.02 now; it does not count). A second calculation that shares no code with this one (the receipt,
the contract's own answer for the book one block earlier, a walk through its levels) gives the same on all 18.

- **8 of the 18 count** (one book, nothing else on that market earlier in the block): true fill is closer to the
  real price than the candle price on **8 of 8**, and equal to it to the last digit on all of them, also a $7,988
  sale that took three levels. The gap between true fill and the real price is 0.00 bps on every one; the candle price
  was 11.6 bps away at the median, 69 bps at most.
- **All 18**, the 10 that do not count included: closer on 17, the same on one ($100, 8.51 bps both).
- **What it shows**: the book rebuilt from the chain is the book each order met. **What it does not**: the delay
  (a Kuru order is priced on the book of the block before it, so the 400 ms of the True fill screen are not in
  it), the perps venue and the limit orders.
- 10 of 18 did not count because public trades come in bursts, several in one block. The owner's orders are single
  and 5 minutes apart. Some will still share a block: takers and makers together wrote to the WETH book in 42 of the
  96 blocks that opened a quarter of an hour on 21 Dec 2026, to the MON book in 7.

| # | Market | Side | Size | Levels true fill took | Real price | True fill | Candle price | True fill gap, bps | Candle gap, bps | Counts |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | MON | sell | $249 | 1 | 0.007396 | 0.007396 | 0.007418 | 0.00 | 29.75 | yes |
| 2 | WETH | buy | $1,000 | 1 | 1,455.66 | 1,455.66 | 1,457.28 | 0.00 | 11.13 | yes |
| 3 | WETH | sell | $7,988 | 3 | 1,466.16 | 1,466.16 | 1,465.58 | 0.00 | 3.98 | yes |
| 4 | WETH | buy | $100 | 1 | 1,468.22 | 1,469.47 | 1,469.47 | 8.51 | 8.51 | no, 8 other logs earlier in its block |
| 5 | WETH | sell | $6,300 | 1 | 1,475.44 | 1,475.44 | 1,477.15 | 0.00 | 11.59 | yes |
| 6 | WETH | sell | $6,299 | 1 | 1,475.27 | 1,475.44 | 1,477.15 | 1.12 | 12.72 | no, 2 other logs earlier in its block |
| 7 | WETH | sell | $427 | 1 | 1,474.96 | 1,475.44 | 1,477.15 | 3.25 | 14.85 | no, 5 other logs earlier in its block |
| 8 | MON | buy | $768 | 2 | 0.007487 | 0.007487 | 0.007466 | 0.00 | 27.96 | yes |
| 9 | MON | buy | $2,066 | 3 | 0.007490 | 0.007489 | 0.007466 | 2.02 | 32.65 | no, 2 other logs earlier in its block |
| 10 | MON | buy | $308 | 1 | 0.007537 | 0.007537 | 0.007485 | 0.00 | 68.99 | yes |
| 11 | WETH | buy | $6,409 | 2 | 1,499.56 | 1,499.56 | 1,498.00 | 0.00 | 10.39 | yes |
| 12 | WETH | buy | $6,409 | 2 | 1,499.56 | 1,499.56 | 1,498.00 | 0.02 | 10.40 | no, 2 other logs earlier in its block |
| 13 | WETH | buy | $4,372 | 2 | 1,499.58 | 1,499.56 | 1,498.00 | 0.19 | 10.57 | no, 4 other logs earlier in its block |
| 14 | WETH | buy | $4,099 | 4 | 1,487.05 | 1,486.84 | 1,487.28 | 1.41 | 1.55 | no, 8 other logs earlier in its block |
| 15 | MON | buy | $499 | 1 | 0.007396 | 0.007396 | 0.007395 | 0.00 | 1.35 | yes |
| 16 | MON | buy | $231 | 1 | 0.007396 | 0.007396 | 0.007395 | 0.00 | 1.35 | no, 2 other logs earlier in its block |
| 17 | MON | buy | $127 | 1 | 0.007396 | 0.007396 | 0.007395 | 0.00 | 1.35 | no, 4 other logs earlier in its block |
| 18 | MON | buy | $162 | 1 | 0.007396 | 0.007396 | 0.007395 | 0.32 | 1.67 | no, 6 other logs earlier in its block |
