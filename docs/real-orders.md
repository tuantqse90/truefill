# True fill against real orders

The README says it plainly: true fill has not been compared with a real order of our own. This is the plan to do
it, with the marks written down and committed on 22 Dec 2026, before the first order. From the first order on nothing
here moves: a result that misses a mark is published as a miss, in the place a pass would have stood. Before it, one
mark was changed and other rules were made more exact, after a rehearsal on other people's public orders; the last
section says what changed, when and why.

## The orders

About 20 small orders, placed by hand by the owner from a fresh wallet. Truefill never signs or sends anything.

| Venue | Orders | Sizes | What it tests |
|---|---|---|---|
| Kuru on Monad, MON/USDC and WETH/USDC | 10 taker orders, 5 round trips (a buy, then a sale): 4 on MON, 1 on WETH | $50, $100, $250, $500 | The book: a thin book, so these orders take several levels |
| Hyperliquid, the perps AAVE, XRP and LINK | 6 taker orders, 3 round trips, 1x | $100 to $150 | A fast book, read from Truefill's own recording |
| Hyperliquid, AAVE and XRP | 4 limit orders resting at the best bid or ask (post only), cancelled after 10 minutes | $50 | The place in the queue: when a resting order fills |

- Kuru: at least 5 minutes between two orders on one market, so the book has filled again and makers have moved
  their quotes before the next order meets it. Mostly MON, because on a weekday afternoon other people write to its
  book in 2 to 5 of 100 blocks, and to WETH's in 34 to 49: an order that shares its block does not count.
- Hyperliquid: two limit orders follow a minute after the opening order on the same market. The closing order takes
  what the limits have left, whatever that is.
- Not BTC or ETH: there the spread is so narrow that the last trade and the book are often the same price, and the
  test would tell nothing. On AAVE, XRP and LINK the book was closer than the last trade at 87 to 94 of 100 random
  moments of 22 Dec 2026.
- A closing order the venue refuses because the price moved is sent once more, then with 1 %, then 2 %. If the first
  filled nothing, the next takes its place in the count; if it filled partly, the first one counts.
- The version tested is the public one, and the simulator inside it is the commit `crates/fill/Cargo.toml` names.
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
- **Hyperliquid**: a taker order is priced on the last book the venue stamped before the order's own time: a book
  with the same time already holds the order. A limit order joins behind everything that book showed at its price and
  is left on Truefill's quoting venue as long as the real one was on the book, or 10 minutes when it filled.
- Each order meets the book as it really was, which already holds the marks of the earlier orders. So a sale
  priced right after a buy is compared on the same book the venue saw, and stands on its own.

`cargo run --release -p truefill-host --example proof -- real --orders orders.txt --out real.json` prints the
table. The lines come from the transaction links: `python3 scripts/real_orders.py links.txt > orders.txt`, which asks
the venue for each order and writes no account down. Hyperliquid's rows need the recordings (`--tapes <folder>`, one
`<COIN>.tape` each, from the `watch` example of `truefill-live`).
`python3 scripts/second_real.py real.json` (Kuru) and `python3 scripts/second_hl.py real.json raw.jsonl` (Hyperliquid,
from a second recording by `scripts/listen_hl.mjs`) then work every row out again without any code of Truefill and end
with an error when one differs.

## When an order counts

- Kuru: only the market, its base token, wrapped MON, USDC, Kuru's account contract and withdrawal limiter, and the
  sender wrote logs in the transaction (anything else means a router or another pool took part), and no other
  transaction touched that market earlier in the same block.
- The perps venue: the recording has no hole around the order.
- An order that does not count is still shown, with the reason. If fewer than 12 taker orders count, the test is
  done again; it is not called a pass.

## The marks

- **Taker orders**: of the 16, true fill is closer to the real price than the candle price on at least 10, and the
  candle price is closer on at most 1. The same distance is a tie: it counts for neither. All three counts (closer,
  the same, further) are published, the median gap between true fill and the real price in bps beside them, and how
  the result stands under the first mark (closer on at least 13 of the 16, a tie counted as a miss).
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

## Resting orders of other people, 22 Dec 2026

Before the owner's four limit orders, the same question was asked about orders that were already there. Hyperliquid
answers publicly when an order was placed, cancelled and filled. 211 limit orders at the best price, on AAVE (76), XRP
(75), AVAX (42), DOGE (9) and SUI (9), $26 to $2,995, placed within 13 minutes, were put on Truefill's quoting venue
at the book of the moment before each one.

- **Filled or not is right on 211 of 211.** 46 filled at the venue and in Truefill: 40 within a second of the real
  fill, 6 later than that, none earlier. All 46 are within the mark for the time.
- **What it does not cover.** Five coins and 13 minutes of one quiet afternoon; orders at the best price only. Most of
  the 165 that did not fill were taken off within 30 seconds, so they say little: the 46 fills and their times are
  the test. Their longest wait was 57 seconds, so the mark of 30 seconds is an easy one here; the second is the
  figure to read. And they are orders of people whose size was already in the book.
- **What it found.** In every version up to 0.1.4, paper market making on Hyperliquid took a quiet market for a lost
  line (36 of these 211 orders fell into such a hole, and were counted here with the limit for silence at 60 s) and
  took 14 of 100 trades from the queue twice. Both are put right in 0.1.5. With the limit at 60 s, the second changed
  none of the 211 answers.
- **Three of the six late ones** are one event: three orders at one price, which a large order left in the same half
  second they joined. The venue shows its book about twice a second, and only what stands there, not who
  left: what was ahead of them can not be read from it.
- `crates/fill/tests/orders.rs` asks again about 76 of them, all on AAVE, before a release. The orders and the stream
  of those minutes are not in this repository. Anybody can make their own with
  `scripts/listen_hl.mjs` and `scripts/real_orders.py`.

### What 0.1.4 showed, and what is right

The same 69 minutes of 22 Dec 2026, four markets, six rules: 24 tests of paper market making on Hyperliquid with 0.1.4
and with the repairs of 0.1.5. Both answers get the same trades and books, 100 ms to place and to cancel, a maker fee of
0.015%. Each cell is the profit after fees, marked to the mid at the end.

| a quote, from the mid, renewed every | AAVE | XRP | DOGE | LINK |
|---|---:|---:|---:|---:|
| $100, 1 bp, 1 s | -$5.80, right -$6.49 | -$9.87, right -$11.41 | -$9.90, right -$11.15 | -$5.36, right -$5.16 |
| $100, 1 bp, 30 s | -$3.80, right -$3.20 | -$6.53, right -$4.91 | -$10.26, right -$7.91 | -$4.57, right -$4.10 |
| $100, 1 tick, 1 s | -$25.26, right -$23.41 | -$37.64, right -$33.76 | -$34.01, right -$35.02 | -$33.27, right -$30.67 |
| $100, 1 tick, 30 s | -$5.44, right -$6.84 | -$5.82, right -$7.60 | -$11.42, right -$9.54 | -$4.62, right -$3.49 |
| $5,000, 1 bp, 1 s | -$42.43, right -$26.60 | -$747.54, right -$698.09 | -$251.69, right -$329.27 | -$202.38, right -$178.65 |
| $5,000, 1 bp, 30 s | -$242.71, right -$180.69 | -$357.35, right -$282.56 | -$532.31, right -$394.38 | -$199.21, right -$188.44 |

- **How far off**: the difference between the two profits, as a share of the right one. In the middle of the 24 it is
  16%, at most 60% (AAVE, $5,000, 1 bp, 1 s). 0.1.4 was too kind in 7 tests and too harsh in 17.
- **Which mistake**: the quiet market taken for a lost line, alone, makes the 16% and the 60%. Trades taken from the
  queue twice move the profit by 1.1% at most, and by nothing to speak of in the middle one.
- The number of fills was 1.3% off in the middle one, 7.8% at most: the time without quotes changes which fills, more
  than how many.
- 24 tests on one afternoon are not every market and every day. The line was never lost in these 69 minutes, and 0.1.4
  reported 75 losses.

## The rehearsal, 22 Dec 2026

The whole path for Hyperliquid once, on 117 public orders of other people from a recording of 72 minutes on AAVE, XRP,
DOGE and LINK: links to lines, lines to prices, and every row worked out again. Chosen by rule before any result.

- **26 market orders of $45 to $177**: true fill closer than the candle price on 20, the same on 6, further on none.
  The median gap to the real price is 0.00 bps.
- **91 limit orders at the best price**: filled or not as at the venue on 90. Of the 61 filled in both, 59 come within
  a second of the real fill and two 48 s late. Those two and the wrong one have one cause: a large order ahead left the
  queue, and the public book does not say who left.

## What changed before the first order

- **22 Dec 2026, the mark for the taker orders.** It was: closer on at least 13 of the 16, the same distance not
  closer. It is: closer on at least 10, and the candle closer on at most 1. The reason: 6 of the 26 market orders of
  the rehearsal were ties, each because the last trade and the book had the very same price. Such an order
  says nothing about either side, and the first mark could have been missed through ties alone. The new one is
  stricter on the thing that matters: one order where the candle is nearer is allowed, not three. The result is also
  given under the first mark.
- **Made more exact**: 8 MON and 2 WETH orders instead of the two in turn; which perps, and why not BTC; the limits a
  minute after the opening order; what happens to a refused closing order; how a Hyperliquid order is read and by
  which commands; that the public version is the one tested.
