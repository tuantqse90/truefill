# Truefill

A desktop strategy tester in the MT5 mould, and an interface built on [Monte](https://github.com/monad-xyz/monte).

Write a bot in Python, test it on past candles, check the same trades against a recorded order book to see how
much of the profit survives a real fill, then run it on paper against live prices.

**v1 is the Strategy Tester and paper trading. Nothing in the app can send an order.**

![The Chart: markets, candles with a bot's trades, the venue's live order book](docs/img/chart.jpg)

**[Watch the tour](https://github.com/tuantqse90/truefill/releases/tag/tour-2026-12-12)**: every screen in 8 minutes,
no voice, captions in English or Vietnamese.

**[Download](https://github.com/tuantqse90/truefill/releases/latest)** the Mac app (Apple silicon or Intel), and see what changed in each
version in the **[changelog](CHANGELOG.md)**.

## Contents

- [What it does](#what-it-does)
- [Screens](#screens)
- [A bot](#a-bot)
- [Built on Monte](#built-on-monte)
- [Architecture](#architecture)
  - [The shape](#the-shape)
  - [The parts](#the-parts)
  - [One call, end to end](#one-call-end-to-end)
  - [How a test runs](#how-a-test-runs)
  - [The bar engine's contract](#the-bar-engines-contract)
  - [How true fill works](#how-true-fill-works)
  - [How paper works](#how-paper-works)
  - [How paper market making works](#how-paper-market-making-works)
  - [Market data](#market-data)
  - [Live books and recordings](#live-books-and-recordings)
  - [What is on disk](#what-is-on-disk)
  - [Rules the code keeps](#rules-the-code-keeps)
- [Tests](#tests)
- [Build and run](#build-and-run)
- [Repository layout](#repository-layout)
- [Network and privacy](#network-and-privacy)
- [Status and limits](#status-and-limits)
- [Licence](#licence)

## What it does

1. **Write.** A bot is one short Python file: a class with `on_bar`, and numbers you can drag (`Param`). The editor
   suggests the whole library as you type, and a mistake is shown as a line number and a sentence.
2. **Test.** The bot runs on the candles and funding you hold, after fees. The Report keeps the last days unseen
   while you tune, and asks four questions of every result: profit on the unseen days, better than holding the
   coin, enough trades, and how much is kept at true fill.
3. **Check.** True fill takes the same orders and fills them again on a recording of the venue's order book: the
   price the candle gave against the price the book would have paid, trade by trade, and where the difference went.
4. **Paper.** The same bot run forward, one closed bar at a time, on live prices with paper money.

| | |
| --- | --- |
| ![Code](docs/img/code.jpg) | ![Report](docs/img/report.jpg) |
| A bot and the test of that very code, side by side | The Report: net after fees and funding, the four checks, days kept unseen |

![True fill: a test's orders priced again on the recorded order book](docs/img/true-fill.jpg)

## Screens

| Screen | What it does |
| --- | --- |
| Chart | Candles of any held market, six timeframes, the venue's live order book beside it, indicators and a bot's trades on the chart |
| Indicators | 140 in groups (averages, trend, momentum, volatility, volume, levels, perps, order book), MetaTrader 5's set of 38 among them, and your own in Python |
| Combine | Rules that must agree, 12 ready-made sets, 136 pairs ranked on your data, a vote of every indicator, indicators stacked on indicators, and "Make it a bot" |
| Bots | Your bot files, 37 starter strategies with their real result on the market you pick, a code editor that suggests the whole library |
| Report | Net profit after fees and funding, every trade, where the money went, the four checks, days kept unseen |
| Replay | The test again, bar by bar, at 1x to 40x |
| Optimise | Two numbers of a bot tried against each other, every pair of values, as a map of the searched and the unseen days |
| Compare | Two saved tests side by side |
| True fill | The test's orders on the recorded order book: candle price against true price, per trade and in total |
| Paper | The same bot run forward on live prices with paper money: pause it, close its position by hand |
| Market making | A quoting rule (a bid and an ask around the mid, a limit, a skew) tested on a recorded order book or quoting on the live book on paper: profit at the mid and at the touch, the spread it earned, what it held, every fill and how it looked a second, ten seconds and a minute later |
| Data | What is on your disk, downloads, gaps, CSV import, order book recordings |
| Docs | The library's own description, and one page to hand to an AI assistant ("Copy for AI") |

## A bot

```python
from truefill import Bot, Param, ema, cross_up, cross_down

class MaCross(Bot):
    fast = Param(15, 5, 60)
    slow = Param(140, 40, 260)
    stop = Param("2%")
    take = Param("4%")

    def on_bar(self, bar):
        fast, slow = ema(self.fast), ema(self.slow)
        if cross_up(fast, slow):
            self.close()
            self.buy(self.cash, stop=self.stop, take=self.take)
        if cross_down(fast, slow):
            self.close()
            self.sell(self.cash, stop=self.stop, take=self.take)
```

On the SOL sample the app ships with (Lighter, 1h, 389 days) this bot makes +$5,066.73 in 118 trades after fees and
funding. Most of the 37 starters lose, and their cards say so.

The library also works without the app:

```
python -m truefill test bots/ma_cross.py --data crates/host/assets/sample_sol_lighter_1h.tfd
python -m truefill docs          # the whole library as one Markdown page
```

## Built on Monte

Monte is an open-source Rust and Python framework for recording market data and running queue-accurate order book
simulations (Apache 2.0, `github.com/monad-xyz/monte`). Truefill puts a desktop window on top of it for people who
write bots on candles:

- **True fill is Monte's order book simulator.** A bar test says when a bot placed its orders. Truefill replays the
  recorded order book of those seconds through Monte's `OrderBookExchangeSimulator` (queue position, latency to the
  venue) and shows what each order would really have paid. Every true fill price comes out of Monte; Truefill
  prices nothing itself.
- Monte is used as a library, unmodified, pinned at one commit in `crates/fill/Cargo.toml` (`monte-simulator`,
  `monte-core`, `monte-engine`, `monte-execution`, `monte-feed`). One file drives it: `crates/fill/src/sim.rs`.
- What Truefill adds around it: candles and funding from five venues kept on your disk, a bar engine with stops, takes,
  fees, funding and leverage, 140 indicators, bots as plain Python files, the tester's screens, paper trading, and the
  recorder that turns a venue's public stream into the recording Monte replays.

Truefill is an independent project. It is not affiliated with Monte's authors or endorsed by them, and the name
Monte is used here only to say where the simulator comes from.

## Architecture

### The shape

One desktop process holds the window and the host. Bots never run inside it: each run is its own Python process.
The maths exists once, in a Rust crate with no I/O, and everything else calls it.

```mermaid
flowchart TB
  subgraph app["Truefill.app (one process)"]
    ui["Screens<br/>React + TypeScript in a WebView"]
    shell["Tauri 2 shell<br/>one command: rpc"]
    host["truefill-host<br/>dispatch(cmd, json)"]
    ui -->|"rpc('area.verb', args)"| shell --> host
  end

  host --> data["truefill-data<br/>venue clients, the store, gaps"]
  host --> live["truefill-live<br/>WebSocket feeds, Kuru followed<br/>through data, recordings"]
  host --> fill["truefill-fill<br/>true fill, market making"]
  host -->|"JSON lines, one process per run"| worker["python -m truefill.worker"]

  worker --> lib["truefill (Python)<br/>Bot, Param, indicators, rules"]
  lib --> py["truefill._core<br/>PyO3 extension"]
  py --> core["truefill-core<br/>series, indicators, rules, the bar engine"]

  host --> core
  live --> fill
  fill --> monte["Monte<br/>order book simulator"]

  data -->|"HTTPS, public data"| venues[("Lighter, Hyperliquid,<br/>Binance, OKX")]
  live -->|"WebSocket, public data"| venues
  data -->|"HTTPS: its own candles, and the book read from<br/>Monad's public RPC, past days and live"| kuru[("Kuru<br/>(on Monad)")]
  data -->|"HTTPS, once a day:<br/>is a newer Truefill out"| github[("GitHub<br/>Truefill's releases")]
  host --> disk[("The app's data folder")]
  data --> disk
  live --> disk
```

Every crate also uses `truefill-core` directly (the table below says who uses what); the drawing leaves those
arrows out to stay readable.

During development the same host is also served over HTTP on `127.0.0.1` by `truefill-dev`, so every screen can be
opened and clicked in a browser. A screen that works through that bridge works in the app, because both call
`dispatch` and nothing else. The bridge is never shipped.

### The parts

| Part | What it owns | Uses |
| --- | --- | --- |
| `crates/core` (`truefill-core`) | Rolling maths over series, the indicator registry and what each draws, the nine order book indicators, rules and votes, the bar engine and its statistics, the dataset and recording formats as bytes. No I/O, no clock, no threads: the same input always gives the same output | serde |
| `crates/py` (`truefill._core`) | The compiled half of the Python library: holds one market's bars, runs a bot over them with the core's engine, computes every indicator with the code the chart draws. PyO3, abi3, Python 3.10 and later | core |
| `python/truefill` | The public library: `Bot`, `Param`, `Indicator`, every indicator by name, rule helpers, the worker, the command line, and the library's description of itself (`truefill.api()`, `truefill.docs()`) | `_core` |
| `crates/data` (`truefill-data`) | One client per venue, the store on disk, downloads page by page, gaps, the archive of old Hyperliquid candles, OKX's daily order book files, Kuru's book rebuilt from the chain, a past day or as it changes, Truefill's own releases on GitHub (`release.rs`) | core |
| `crates/live` (`truefill-live`) | One market's order book and trades over the venue's public WebSocket (or, for Kuru, followed on the chain by a follower the host hands in), recordings of them, and taps that hand every event to a reader (paper market making) | core, fill |
| `crates/fill` (`truefill-fill`) | True fill: a test's orders priced on a recording, where the difference went, what a recording holds and its picture, venue messages into events. Paper market making: a quoting rule whose resting orders the same simulator fills | core, Monte |
| `crates/host` (`truefill-host`) | Everything the window can ask, behind `dispatch(cmd, json)`: one file per area in `src/cmd/`, the pool of Python workers, long jobs, the bell, the daily look for a newer version (`cmd/update.rs`) | core, data, live, fill |
| `crates/dev` (`truefill-dev`) | The host over HTTP on `127.0.0.1`. A developer tool | host |
| `app/src` | The screens: React 19, TypeScript, Vite, CodeMirror for the editor, a canvas chart of its own (`chart/draw.ts`) | the host, through `rpc` |
| `app/src-tauri` | The Tauri 2 shell: the window, the tray, the `rpc` command, finding the Python that ships inside the app | host |
| `bots/` | The 37 starter bots New bot offers, in six groups, and the blank file. Compiled into the host | the Python library |
| `golden/` | The design kit's reference maths in JavaScript. Only an oracle for the tests | |

### One call, end to end

A screen never computes a figure. It asks, and draws the answer:

```ts
const report = await rpc('test.run', { file: 'ma_cross.py', market: { venue: 'lighter', symbol: 'SOL', tf: '1h' } });
```

- In the app `rpc` is a Tauri command; in a browser it is `POST /rpc` to the bridge. Both end in
  `truefill_host::dispatch(&host, "area.verb", args)`.
- The answer is always `{"ok": true, "result": …}` or `{"ok": false, "error": {code, message, detail}}`. `code` is
  for the screen to branch on, `message` is a sentence for the person.
- The areas: `app`, `settings`, `job`, `notify`, `market`, `ind`, `combine`, `bots`, `test`, `fill`, `live`, `paper`,
  `quote`, `account`.
- Work that takes longer than a click (a download, an optimise run, a long test, a true fill check, a market making
  test) is a **job**:
  the command answers with a job id, the screen asks `job.get` until it ends, and `job.cancel` stops it.
- What changes on its own (a paper bot traded, a recording lost its venue) becomes a line in the bell
  (`notify.list`), and the window follows the host's events with `app.events`.

### How a test runs

```mermaid
sequenceDiagram
  participant S as Screen
  participant H as Host (Rust)
  participant W as Worker (Python process)
  participant C as truefill._core (Rust, in the worker)
  S->>H: rpc test.run {file, market, params}
  H->>H: read bars and funding from the store, write the market as a .tfd file
  H->>W: {"cmd": "test", file, data, params, i0, i1, cap, fee, lev, funding}
  W->>C: Session.load(data), configure
  loop every closed bar
    C->>W: bot.on_bar(bar)
    W->>C: indicator reads, buy / sell / close
  end
  C-->>W: trades, balance line, statistics
  W-->>H: {ok, result, printed} or {ok: false, error: {type, message, line}}
  H-->>S: the whole range, the searched stretch, the unseen days, and the figures around them
```

- **A bot never runs inside the app.** One Python process per run (`python -m truefill.worker`, JSON lines on stdin
  and stdout). A process that hangs or dies is killed and replaced; the app only ever waits with a limit (30 seconds
  for a run from a click, longer for a job).
- **A mistake in a bot is an answer, not a failure**: `{error: {type, message, line}}`, which the editor shows as
  "Line 18" and a sentence.
- **A bot only ever sees closed bars.** The session keeps a cursor at the bar about to open; a series reads up to the
  bar before it.
- **A test is three runs** of the same bot: the whole range, the stretch you tuned on, and the last days kept
  unseen (100 by default). The host adds what the Report shows next to them: holding the coin instead, months, where
  the money went, the four checks.
- Optimise is the same run over a grid of two parameters, as a job; Replay and Compare read a finished test.

### The bar engine's contract

Every test, every optimise run and every paper bot moves money through one file, `crates/core/src/engine.rs`:

- a bot decides when bar `i - 1` has closed; what it placed fills at the **open of bar `i`**;
- a size is an amount in USD or a share of the balance at the moment of the fill;
- the taker fee is paid on the notional at entry and at exit;
- inside a bar a stop is checked before a take; a stop fills at the worse of the open and the stop price;
- funding is paid at the close of every bar a position is open, on the notional at that close;
- a position still open at the end is closed at the last close;
- leverage and "charge funding" are settings of a test, not of a bot (1x and on by default). A loss that reaches
  the whole balance is a `Liquidated` trade, and nothing opens after it.

### How true fill works

A candle test fills every order at one price. True fill asks what the same orders would have paid.

1. **A recording.** `truefill-live` writes what the venue's public stream sends for one market: whole books, level
   changes, public trades, in the order they arrived. For OKX a past day can also be read from the venue's own
   daily files into the same kind of recording. Kuru's order book lives on Monad and has no stream: it is followed
   on the chain as it changes, and any past day of it is read from the chain the same way: the book at a block, then
   every order rested, removed or filled, block by block (see below).
2. **The orders.** For every trade of the test that falls inside a recording:
   - the entry is a taker order decided at the open of the entry bar, reaching the venue `delay` ms later;
   - a stop exit fires at the first moment the recording shows the stop level reached, then a taker order;
   - a take exit is a limit order resting at the take price from the entry's fill on, keeping its place in the queue;
   - any other exit is a taker order at the open of the exit bar.
3. **The venue.** Each order is given to Monte's order book exchange simulator, which is fed the recording in its
   own order. An order takes the best level, then the next, until it is filled. Fees are computed by Truefill.
4. **The answer.** True net against candle net, split into three parts in USD: `delay` (the price moved between the
   decision and the venue acting), `stop` (a stop's fill against its level), and `book` (spread and depth, and a
   take order's better price).

A recording can be a day of a busy market, tens of millions of events, and a trade can be held for days. The check
reads a recording two minutes at a time; a test holds that answer equal, bit for bit, to the check on the whole
recording at once.

### Kuru's book from the chain

Kuru is an order book on Monad: every order rests in a contract, and every change of the book is a log of it. A past
day of a Kuru market becomes a recording like any other (`crates/data/src/kuru/chain.rs`):

1. The day's first and last blocks are found by their time. The book at the block before is read from the market's
   own `getL2Book` view, and written as the first whole book.
2. The market's logs are read in order, 100 blocks a call, 40 calls a request: an order rested, an order removed, a
   fill (with what is left of the resting order). The book is kept order by order, so a removal takes off exactly
   what that order had. A fill prints a trade at its block's time; then the new size of every level it changed.
3. Every 1,000 blocks (about five minutes), and wherever a passive band moved, the book is read from the chain
   again and its levels win. An order can be shrunk by the contract without a log (`minSizeAfterBlock`), and this is
   where that is caught.
4. The book is written whole at every minute mark. A quiet minute has no event at all: every block was read and
   nothing changed. So true fill calls a recording from the chain broken only after 65 seconds without an event,
   where a venue's stream is broken after 5.

Measured on 17 Dec 2026: rebuilt this way the book was the chain's own at every check over 15 minutes of WETH and a
whole quiet day of MON (288 checks, 31,500 logs, not one level off); on a busy day of MON in November (1.34 million
logs) 110 levels were set in 286 checks. A block's time is its second from the chain and its place in that second
from Monad's steady pace (about 302 ms a block), so a time is off by less than a block. A quiet day takes about a
minute and a half to read, a busy one under three.

**Live.** Recording a Kuru market follows the same steps on the chain's newest finalized block (about two blocks
behind the newest, so no log read is ever taken back): its book read whole, then about once a second the logs of
the blocks finalized since, read against the chain's book every 1,000 blocks and written whole at every minute mark.
Measured on 18 Dec 2026: 70 seconds of WETH were 58 reads, the book within 0.2% of the market's price, the events
about 1.1 s behind the chain (the time of each event is still its block's).

### How paper works

A paper bot is the tester run forward. It is a copy of a bot's code, its parameters, its market, its paper money
and the bar it started at. When a bar has closed on the venue, the new candles and the funding charged at that
close are fetched into the store, and the bot is run through its Python process on the stored bars from its start
bar to the last closed one. What the tester says for those bars **is** the paper bot: same engine, same fees, fills
at the next bar's open. The trades that were not there the run before are the fills.

- One fetch per market per bar, however many bots share the market. Never the bar that is still forming.
- What a person does by hand (Pause, Resume, Close position) is a list on the bot that the tester is handed with
  every run. It is replayed, never patched in.
- A paper bot is compared with the newest saved test that ran with the same numbers.
- Paper bots resume when the app starts, and while one runs, closing the window hides it and the app stays in the
  tray.
- Nothing here places, signs or sends an order anywhere.

### How paper market making works

A quoting rule keeps a bid and an ask around the mid. It runs on the simulated venue true fill uses, over a recording
(`quote.test`, a job) or forward on the live book (`quote.start`, a quote bot on paper). Both hand the same `Quoter`
(`crates/fill/src/quote.rs`) the book's events in order, and it answers the same whichever way they come.

```mermaid
flowchart LR
  rec[("A recording<br/>tapes/")] -->|"two minutes at a time"| q
  feed["A live feed<br/>truefill-live"] -->|"a tap: every event,<br/>from the whole book on"| q
  q["Quoter<br/>truefill-fill, quote.rs<br/>the rule: a bid and an ask"] -->|"quotes that only rest,<br/>cancels"| sim["The simulated venue<br/>sim.rs: Monte's level queue"]
  sim -->|"rested, refused,<br/>gone, filled"| q
  q --> answer["The answer<br/>fills, inventory, cash, profit,<br/>markouts, time quoted"]
  answer --> disk[("quotes/")]
```

- **The rule.** Each quote sits the half spread from the centre (bps of the mid, or ticks of the book), rounded away
  from the centre onto the book's own price step and never at or through the other side's best price. The centre is
  the mid, moved against what is held by up to the skew when the limit is reached. A quote is the size (coins, or
  dollars at the mid), or what is left below the most to hold. Every refresh of the stream's own time the quotes are
  looked at again: one still at the right price keeps its place in the queue, any other is cancelled and a new one
  sent. Bid only or ask only quotes one side.
- **The venue.** One simulator for the whole stretch, fed every event once. A quote is a limit order that only rests:
  it reaches the book after the venue's delay and is refused there if it would take at once. It joins the back of
  its price's queue (what trades at its price takes what was ahead first; a drop no trade explains is a cancel,
  mostly behind it) and fills when trades reach it or the book moves through it. A cancel takes its own delay, and
  the quote can fill until it lands. The delays a run starts from: Lighter 50 ms for a quote and 350 ms for a cancel
  (its standard account holds cancels 300 ms and lets an order that only rests straight through), Kuru 400 and 400
  (each is a transaction), the others 100 and 100.
- **The fee.** The maker fee is a setting. It starts at the venue's base account: Lighter's standard account 0,
  Hyperliquid 0.015%, Binance and OKX 0.02%. Kuru sets a fee per market on the chain, which is not read yet: it
  starts at 0, and the answer says the fee is not known (`fee_from`: `venue`, `set` or `unknown`).
- **The answer.** Every fill (time, side, price, size, fee, the mid before it, what was held after it), the inventory
  and the profit over time, cash, fees, and the profit marked to the mid in three parts: the spread earned (each fill
  against the mid before it), what holding the inventory made as the price moved, and fees. Next to it the profit at
  the touch (what is held valued at the bid when long, the ask when short) and the book's spread at the end: a book
  whose side has emptied puts the mid far from any price a trade could happen at. Markouts at 1 s, 10 s and 60 s
  (the mid then against each fill's price, for its side, weighted by the fill's dollars), and the share of the time
  a quote rested on each side. The newest 2,000 fills are listed; the totals count every one.
- **Holes.** More than 5 s without an event (65 s on Kuru) is a hole: every quote is taken as gone, the venue starts
  again from the book after it, a markout that falls inside it is not known, and its time is left out of the shares.
- **Paging.** A test reads the recording two minutes at a time (a busy day is tens of millions of events).
  `crates/fill/tests/quote.rs` holds the answer equal, bit for bit, to the answer on the whole recording at once and
  to the same events handed over in chunks, as a live feed does.
- **Live.** A quote bot holds a tap on the market's feed (`Feed::tap`: the events a recording gets). It takes them in
  every 200 ms, shows its answer every second and writes it to `quotes/<id>.json` at a new fill and every 10 s. A bot
  that was on when the app closed goes on when it opens: the time between is a hole, and what rested is gone. A tap
  that falls a million events behind starts again from the whole book, and that is a hole too.
- **The limit.** The most to hold stops a quote that would add to what is held, valued at the mid when the quote is
  sent. It never sells what is held: coins bought cheaply that doubled are worth twice the limit.
- Nothing here places, signs or sends an order. A quote only ever rests on the simulated venue.

Measured on 17 Dec 2026 (UTC): a quote bot on Lighter SOL for five minutes, and a test over the same five minutes of
a recording made beside it, gave the same answer fill for fill (353 fills, $9.48 lost at the mid, 80% of the time
quoted on each side). Five minutes of that market (51,020 events) test in 30 to 40 ms; a whole day of Kuru MON read
from the chain (14 Dec, 358,977 events) in 0.15 to 0.2 s. That day Kuru's MON book stopped at 22:34 with its best ask
at 0.0204 against a bid of 0.00715: marked to that mid the default rule lost $1,102, at the touch $1,723.

### Market data

| Venue | Markets | Default taker fee | History from |
| --- | --- | --- | --- |
| Lighter | perps | 0.028% | 17 Jan 2025 |
| Hyperliquid | perps | 0.045% | 1 Jan 2023 |
| Binance | USD-M futures | 0.05% | 8 Sep 2019 |
| OKX | swaps | 0.05% | 25 Feb 2022 |
| Kuru (Monad) | spot against USDC: MON, WETH, cbBTC, XAUt0 and the stock tokens NVDAx, SPYx, TSLAx, QQQx, EWYx, ANTx | 0.095% | 15 Oct 2026 (ANTx 17 Nov) |

- Six timeframes: 1m, 5m, 15m, 1h, 4h, 1d. Each is kept as it was downloaded.
- One client per venue (`crates/data`): blocking calls, one request at a time per venue, paced below what the venue
  allows. Binance bans an address after bursts, so the client keeps to 2 calls a second and never retries inside a ban.
- A download fetches what the store lacks, page by page, so a cancel or a crash keeps what arrived.
- **Funding has one rule.** A bar's funding is the payment the venue charged at that bar's close, on every venue
  and every timeframe.
- **Only closed bars are history.** No test trades the bar that is still forming, and paper never takes it in.
- Hyperliquid serves only its latest 5,000 candles. Older ones come from Truefill's archive.
- Kuru's candles are its own (its data API, no key): the trades of its book only, a flat candle for a minute without
  a trade, 5,000 a call. It makes 1m, 5m, 1h and 1d; 15m and 4h are made here from its 5m and 1h. Candles downloaded
  before 18 Dec 2026 came from Truefill's archive (the token's price over every exchange of Monad): the first launch
  of a newer app drops them once and they download again. Spot: no funding. Its taker fee depends on the taker's tier
  (0.035%, 0.095% or 0.2% in the trades read on 17 Dec 2026); the default is the middle one, and Settings changes it.
- A CSV of candles can be imported as its own market. It has no funding, and whatever needs a venue (update, order
  book, true fill, paper) says so in a sentence.
- The app ships with one market so it works offline on first launch: SOL on Lighter, 1h, 389 days, the venue's own
  bars and funding.

### Live books and recordings

A feed is one connection on its own thread: it keeps the book as the venue last described it and the latest trades,
connects again when the line drops, and, while a recording is on, writes every event to a file.

- The file is blocks of events, deflated, with a whole book every few minutes so a reader that wants an hour out of
  a week starts at the nearest such block. A file cut in the middle (the app was killed) reads up to its last whole
  block.
- A recording is only what the venue sent. No account, no key, nothing about the user.
- The nine order book indicators (heatmap, walls, trade bubbles, spread, imbalance, depth and the rest) read a
  recording, not candles.

### What is on disk

Everything lives in one folder (`~/Library/Application Support/xyz.truefill.app` on macOS). Nothing is kept
anywhere else.

```
bots/                     your bot files (.py)
indicators/               your own indicators (.py)
data/markets/{venue}/{symbol}/{tf}.bars      48-byte records: time, open, high, low, close, volume
data/markets/{venue}/{symbol}/funding.bin    16-byte records: time, percent
data/markets/{venue}/{symbol}/x_{key}.bin    an extra series: open interest, long/short, ...
tapes/{venue}/{symbol}/{start ms}.tape       an order book recording
tapes/{venue}/{symbol}/{day ms}.day.tape     a day read from the venue's own files (OKX) or from the chain (Kuru)
tests/                    saved tests and their list
optimise/                 the last search of each bot
fills/                    the last true fill check of each bot
paper/                    each paper bot: its state and its own copy of the code
quotes/                   market making: each test on a recording and each quote bot on paper (rule, answer, fills)
cache/                    markets as .tfd files, handed to a bot's process
settings.json             the look, the defaults of a new test, the chart
notifications.json        the bell
```

Every number in the store is a little-endian `f64`, records are sorted by time, and a file is never changed in
place: the new content is written beside it and renamed over it. The layouts are stable across updates, because
people keep their data.

### Rules the code keeps

- **One implementation of every formula**, in `truefill-core`. The chart, the tester, the Python library and paper
  bots all call it.
- **The UI never computes a figure.** A new figure is a new field in the host's answer.
- **Nothing a bot reads at a bar may change when later bars arrive.** An indicator that redraws its past is refused
  to bots; a line drawn back in time is never handed over.
- **The Python API is public and stable**: the screens generate code against it ("Make it a bot"), so a rename
  there would break saved bots.
- **The library describes itself.** The editor's suggestions, the Docs screen and the "Copy for AI" page all draw
  one description that the library produces. No screen holds a name or a signature of its own.
- **Nothing asks for an account.** Every screen works signed out.
- **Requests carry nothing about the user**: a generic `User-Agent`, no cookies, no key.

## Tests

| What | Where | What it holds |
| --- | --- | --- |
| Golden figures | `cargo test -p truefill-core` | Every indicator, the engine, the 12 ready-made sets and the 136 pairs equal the design's reference maths to 1e-9. MaCross 15 / 140, stop 2%, take 4% on the sample is +$5,066.73 in 118 trades |
| No future | `crates/core/tests/no_future.rs` | Every indicator a bot may call, computed on the whole data and on its first bars only, gives a bot the same lines, figure and direction |
| Hours are hours | `crates/core/tests/hours.rs` | A value an indicator calls "Hours" is the same on 15m, 1h and 4h bars at the same close |
| Starters | `crates/host/tests/starters.rs` | Each of the 37 starter bots runs on the sample without a mistake and trades |
| Paper | `crates/host/tests/paper.rs` | Pause, Resume and Close by hand, replayed, equal a plain test |
| True fill in pages | `crates/fill/tests/paged.rs` | The check a stretch at a time equals the check on the whole recording, bit for bit |
| Market making | `crates/fill/tests/quote.rs`, `crates/fill/src/quote.rs` | A quoting rule over three recordings, whole, a page at a time (40 ms to an hour) and in chunks as a live feed hands them over, gives one answer bit for bit; the queue, refused quotes, cancels that take time, the limit, holes and a bot that goes on after a restart |
| The library | `python/tests/test_golden.py`, `test_api.py` | The Python library against the design, and its description of itself: every name has its sentence, every whole bot of the guide runs |

```
node golden/export.mjs                 # writes the golden files the Rust tests read
cargo test -p truefill-core -p truefill-data -p truefill-fill -p truefill-live -p truefill-host
.venv/bin/python python/tests/test_golden.py && .venv/bin/python python/tests/test_api.py
```

## Build and run

Needs Rust 1.85 or later, [uv](https://docs.astral.sh/uv/), [Bun](https://bun.sh) and Node. Built and run on macOS.

```
git clone https://github.com/tuantqse90/truefill && cd truefill
```

The Python library:

```
uv venv .venv --python 3.13 && VIRTUAL_ENV=$PWD/.venv uvx maturin develop --release
.venv/bin/python -m truefill test bots/ma_cross.py --data crates/host/assets/sample_sol_lighter_1h.tfd
```

The window:

```
cd app && bun install && bun run tauri dev
```

The screens in a browser, through the bridge:

```
cargo run -p truefill-dev -- --root target/dev-root --python .venv/bin/python --port 4710
cd app && bun run dev                  # http://127.0.0.1:5310
```

A release build for macOS:

```
sh scripts/bundle_python.sh            # Python and the library go inside the app
cd app && bunx tauri build --bundles app --config src-tauri/tauri.bundle.conf.json
sh scripts/make_dmg.sh                 # target/release/bundle/dmg/Truefill_<version>_<arch>.dmg
```

The Intel image, from a Mac with Apple silicon (its self-check runs under Rosetta):

```
TARGET=x86_64-apple-darwin sh scripts/bundle_python.sh
cd app && bunx tauri build --target x86_64-apple-darwin --bundles app --config src-tauri/tauri.bundle.conf.json
TARGET=x86_64-apple-darwin sh scripts/make_dmg.sh   # target/x86_64-apple-darwin/release/bundle/dmg/Truefill_<version>_x64.dmg
```

The image has an ad hoc signature only. It is not signed with a Developer ID and not notarised.

## Repository layout

```
crates/core   the maths: series, indicators, rules, the bar engine, datasets, recordings as bytes (no I/O)
crates/py     the compiled core of the Python library
python/       the Python library `truefill`: Bot, Param, every indicator, the worker, the command line
crates/data   venue clients and the store on disk
crates/live   the venues' public WebSockets and order book recordings
crates/fill   true fill and paper market making: orders replayed on a recording through Monte
crates/host   everything the window can ask, behind one function
crates/dev    the host over HTTP for development
app/          the window: React + TypeScript (app/src) in a Tauri 2 shell (app/src-tauri)
bots/         the 37 starter bots
golden/       the reference maths the tests compare against
scripts/      packing the sample market, bundling Python, making the disk image
docs/img/     the pictures of this page
```

## Network and privacy

- The app talks to the four venues' **public** market data endpoints (HTTPS for candles and funding, WebSocket for
  the live book), to OKX's public files for a past day's order book, to Monad's public RPC for Kuru's order book,
  live and past days (`https://rpc.monad.xyz`, no key: the market contracts' logs and their `getL2Book` view), to
  Kuru's data API for its markets and candles (`https://api.mainnet.kuru.io/api/v1/markets`, no key), and to
  Truefill's archive for old Hyperliquid candles (`GET https://api.getchord.xyz/v1/hl/candles`, no key), and to
  GitHub to see whether a newer Truefill is out (below). Nothing else.
- Once a day, and when you press Check now in What's new, the app reads this repository's list of releases
  (`https://api.github.com/repos/tuantqse90/truefill/releases`) and, when one is newer, its `CHANGELOG.md`
  (`https://raw.githubusercontent.com/tuantqse90/truefill/main/CHANGELOG.md`). The same bare request as the venues':
  no key, nothing about you or your Mac. A newer version is said once in the bell; Download opens the disk image in
  your browser and nothing installs itself. Settings, "Look for a new version once a day", turns it off.
- A paper bot's long position on Kuru can be opened in Chord (`https://getchord.xyz`) in your own browser, with the
  order filled in: Truefill writes the link and asks the system to open it, sends nothing itself, and places nothing.
  Only Chord addresses and this repository's release pages are opened this way.
- No account is needed and no key is ever asked for. An account, if you make one, is a name and a key kept in the
  keychain of your Mac; nothing is sent anywhere.
- No telemetry. Bots, tests, data and recordings stay in the app's folder, and "Export everything" hands you your
  bots, tests and journal as one zip.

## Status and limits

- **No live trading.** v1 is the tester and paper. There is no code path that signs or sends an order.
- True fill needs a recording of the seconds a trade happened in: one you recorded, or for OKX a past day read from
  the venue's files, or for Kuru a past day read from the chain. A test over a year is checked only where a recording
  covers it.
- True fill has not been compared with a real executed order, nor paper market making with a real quote.
- Paper market making is one built-in rule. A maker bot of your own in Python (a bot that hears the book) is not
  there yet. Kuru's maker fee is not read from the chain: it is 0 unless you set it.
- macOS only so far. No Windows or Linux build has been made, and the macOS build is unsigned.
- Syncing an account between machines is not turned on.
- Alerts are lines in the app's bell; no system notification is sent.

## Licence

Apache 2.0, the whole repository: see [`LICENSE`](LICENSE).

Monte is Apache 2.0 as well, copyright its authors. Truefill uses it unmodified, as a library. The app carries both
licence texts and a NOTICE in `Truefill.app/Contents/Resources/licenses/` (source: `app/src-tauri/resources/licenses/`).

The logos in `app/public/coins/` belong to their owners. They are there only to name a market.
