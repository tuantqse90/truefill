# Truefill

A desktop strategy tester in the MT5 mould, and an interface built on [Monte](https://github.com/monad-xyz/monte).

Write a bot in Python, test it on past candles, check the same trades against a recorded order book to see how
much of the profit survives a real fill, then run it on paper against live prices.

**v1 is the Strategy Tester and paper trading. Nothing in the app can send an order.**

![The Chart: markets, candles with a bot's trades, the venue's live order book](docs/img/chart.jpg)

**[Watch the tour](https://github.com/tuantqse90/truefill/releases/tag/tour-2026-12-12)**: the app of 12 December 2026
in 8 minutes, before Market making and Bring trades. No voice, captions in English or Vietnamese.

**[Download](https://github.com/tuantqse90/truefill/releases/latest)** the Mac app (Apple silicon or Intel), and see what changed in each
version in the **[changelog](CHANGELOG.md)**. There is no app for Windows or Linux to download.

Truefill is not notarised by Apple yet, so macOS stops it the first time:

1. Drag Truefill from the disk image to Applications.
2. Open it. macOS says it could not check the app. Click Done.
3. System Settings, Privacy & Security, Open Anyway. It asks for your password.

No Open Anyway there? It stays for about an hour: open Truefill again, click Done and look again. Still not there? Run
`xattr -dr com.apple.quarantine /Applications/Truefill.app` in Terminal, then open Truefill.

Your first test: Start, "Test a bot here", "Create the bot". A year of SOL candles is inside, so nothing is downloaded, and
the result stands beside the code.

## Contents

- [What it does](#what-it-does)
- [Screens](#screens)
- [A bot](#a-bot)
- [How much of a backtest survives the book](#how-much-of-a-backtest-survives-the-book)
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
2. **Test.** The bot runs on the candles and funding you hold, after fees. The last 100 days, at most half the range,
   are the unseen days: they stay out of the figures you choose by, beside the code, in Combine and while you try
   numbers in the Report. Compare measures by the days before them and shows them in a row of their own. The Report of
   the finished bot shows them, and asks four questions of every result: profit on the unseen days, better than holding
   the coin, enough trades, and how much is kept at true fill. Once you have looked at those days they are no longer
   unseen. For a fresh check, get newer candles.
3. **Check.** True fill takes the same orders and fills them again on a recording of the venue's order book: the
   price the candle gave against the price the book would have paid, trade by trade, and where the difference went.
4. **Paper.** The same bot run forward, one closed bar at a time, on live prices with paper money.

| | |
| --- | --- |
| ![Code](docs/img/code.jpg) | ![Report](docs/img/report.jpg) |
| A bot and the test of that very code, side by side | The Report: net after fees and funding, the four checks, days kept unseen. One example, up $12 on candles |

![True fill: a test's orders priced again on the recorded order book](docs/img/true-fill.jpg)

Six trades of the same bot had a recorded book: -$117 on candles, -$131 filled on it.

## Screens

| Screen | What it does |
| --- | --- |
| Chart | Candles of any held market, six timeframes, the venue's live order book beside it, indicators and a bot's trades on the chart |
| Indicators | 140 in groups (averages, trend, momentum, volatility, volume, levels, perps, order book), MetaTrader 5's set of 38 among them, and your own in Python. 120 read the market's own candles and funding, nine an order book you recorded. Eleven read figures of the same coin on Binance (open interest, long and short accounts, taker volume, premium) or on Hyperliquid (the two gaps between venues); they come after the candles. Binance keeps open interest and the accounts for 30 days. Where a market has none the app says why, a bot that asks for them stops, and they have no alert and no paper bot |
| Combine | Rules that must agree, 12 ready-made sets with the best on your data first, 16 indicators tried in pairs, a vote of every indicator that has a direction, indicators stacked on indicators, and "Make it a bot" |
| Bots | Your bot files, 37 starter strategies with their real result on the market you pick (without the last 100 days), a code editor that suggests the whole library |
| Report | Net profit after fees and funding, every trade, where the money went, the four checks, days kept unseen |
| Replay | The test again, bar by bar, at 1x to 40x |
| Optimise | Two numbers of a bot tried against each other, every pair of values, as a map of the searched days. A switch shows the unseen days, and a pair picked there says so |
| Compare | Two saved tests side by side |
| True fill | The test's orders on the recorded order book: candle price against true price, per trade and in total |
| Bring trades | The trades of a test you ran elsewhere (TradingView, backtesting.py, Freqtrade, vectorbt, a CSV) on OKX's order book, with no bot to rewrite |
| Paper | The same bot run forward on live prices with paper money: pause it, close its position by hand |
| Market making | A quoting rule (a bid and an ask around the mid, a limit, a skew), or a maker bot of your own in Python, tested on a recorded order book or quoting on the live book on paper: profit at the mid and at the touch, the spread it earned, what it held, its fills and how each looked a second, ten seconds and a minute later |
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

On the SOL sample the app ships with (Lighter, 1h, 400 days, 387.5 of them traded) this bot makes +$5,066.73 in 118
trades after fees and funding. Without the last 100 days, as the app shows it beside the code, it is +$3,846.54 in 88.
Most of the 37 starters lose, and their cards say so.

The library also works without the app. Truefill is not on PyPI. A package of that name there is not ours. Build it
from this repository with Rust 1.95 or later and uv (Build and run). Bun and Node are only for the window.

```
.venv/bin/python -m truefill test bots/ma_cross.py --data crates/host/assets/sample_sol_lighter_1h.tfd
.venv/bin/python -m truefill docs          # the whole library as one Markdown page
```

A test without a trade says why and ends with exit code 1, as a bot's mistake does. A wrong option ends with 2, a file
that is not there with 1.

Your own candles go in from Python: `s = truefill.Session.from_columns(t, o, h, l, c, v)` takes six lists of one length,
`t` the open time of each bar in milliseconds, UTC. `truefill.test("my_bot.py", s)` then gives the report as a dict. It
takes a fee of 0.028% a side on every market; give your venue's with `fee=0.0005`. The first 300 bars only warm up the
bot (`i0=300`), so a shorter file gives no trade, and these candles carry no funding. In the app, a CSV of candles comes
in from the Data screen.

On a Mac the app is also a command, `truefill`. It opens no window and uses the Python inside the app. (In an activated
Python environment that word is the library's own command, which reads no CSV.) Homebrew
(`brew tap tuantqse90/truefill`, `brew trust tuantqse90/truefill`, `brew install --cask truefill`) puts it on your
path. With the disk image, make the link once yourself:

```
sudo mkdir -p /usr/local/bin && sudo ln -s /Applications/Truefill.app/Contents/MacOS/truefill-app /usr/local/bin/truefill
truefill test my_bot.py --data candles.csv --fee 0.05%
```

macOS blocks the command as it blocks the app, until you have allowed Truefill once. From the source, once the Python
library is built (Build and run):

```
cargo build --release -p truefill-cli
target/release/truefill test my_bot.py --data candles.csv --python .venv/bin/python
```

It reads the CSV as the app does and gives the app's figure for the same deposit, fee and leverage. It does not read the
app's Settings: unless told, it takes $10,000, 0.028% a side, 1x and 100 unseen days. `--json` prints the answer as one
object, and `truefill --help` lists the rest. The command trades every candle after the first 300, the unseen days too,
and says when those are in the figure (`unseen_note` in the JSON). Exit code 0 is a result. 1 is no result: the bot made
a mistake or no trade, it stopped when the unseen days ran alone, the test broke off, or the answer could not be
written. 2 is a wrong file or option. What the bot prints goes to the messages (stderr), its last lines. Only the `.py`
files directly beside the bot come along, no folders and no data files.

The same command prices trades on a real order book, as Bring trades does in the app: the trades of the test it just ran,
or the list of another tester (the files of "Trades of another tester" below).

```
truefill test my_bot.py --data SOL_1H.csv --fee 0.05% --fill
truefill fill trades.csv --market SOL
```

The fee is the test's own, so give the venue's, as here. The command first says how many trades there is a book for, how
many files that is and how large they are, and stops there, with exit code 1. With `--yes` it reads them, one file a
day, drops each one, and prints what a real fill leaves, where the rest went, and how many trades have no price and why.
`--days 28` is the newest four weeks (as in the app), `--days 90` or `--days all` more, `--trades` a line for each trade
of the days it read. What the prices mean is the same as in the app, and so are the limits printed under them. A trade
without a price is in no sum. When a day could not be read, the figure of the others stands and the exit code is 1.

The open and close of a bot's candles are compared with the venue's own, to the last digit, on every day that would be
priced: 95 of 100 candles of each day have to be the same. A day that differs (a clock that is not UTC all year) is
named, and there is no figure. When too few match on any day (another venue, spot prices), the command says that
instead.

A test sends and downloads nothing by itself; `--fill` and `truefill fill` ask the venues. The command works in a temporary
folder that it deletes, and never opens the app's folder. Your bot is another matter: it runs like any program on this
computer, with your rights. It can open files and use the network, so read a bot from somebody else first.

## How much of a backtest survives the book

| Kuru on Monad, 8 to 14 Dec 2026 | Gap per trade, median: $100 · $1k | Profit kept by the bots that made money on candles: $100 · $1k | Entries the 1% limit could not fill: $100 · $1k |
|---|---|---|---|
| WETH, 5m bars | 7.5 · 8.4 bps | 16% · 29% | 0 · 6% |
| cbBTC, 5m bars | 9.6 · 11.6 bps | became a loss · 31% | 0 · 14% |
| MON, 5m bars | 28.4 · 28.9 bps | became a loss · became a loss | 7 · 8% |
| WETH, 15m bars | 8.3 · 9.0 bps | 37% · 16% | 0 · 6% |
| MON, 15m bars | 28.1 · 27.0 bps | 34% · 57%¹ | 7 · 8% |

Every starter bot was tested on candles, then again with true fill on Kuru's own order book of the same seconds, with
Kuru's fee of those days, 0.02% a side (0.045% since 22 December 2026), and its whole deposit in each order. Long trades
only, as a spot market allows, and a 1% price limit (a switch on the True fill screen, off unless you set it): an entry
the book could fill only further than 1% from the last trade is not made, and its trade is in neither column, so both
describe only the trades that could be made. An exit is sent again until it is sold, the third time within 2%. On WETH
and cbBTC the median trade lost 7.5 to 11.6 bps to the book, on MON 27.0 to 28.9, beside the fee. This table covers
orders of $100 and $1,000. Larger sizes can be run with the same study.

MON, WETH and cbBTC are three of Kuru's ten markets, the three coins among them: the other seven are tokens of gold,
stocks and funds. The result holds for these three in this week, with each starter's own settings, not for a quieter
market. Measured on 22 December 2026 with Truefill 0.1.5: a run of today leaves out a few trades. ¹ Partly the luck of
that week: 38 trades could not be sold whole by their first order, and the later orders sold them $381 better than the
candles. True fill cannot see hidden orders or anyone reacting to yours. The method, every bot and the worst trades are
in [docs/proof-2026-12.md](docs/proof-2026-12.md).

```
# the days must be among the last 28, the ones the app lists; a folder of its own, and whole paths
# it takes the fee of a new app, now 0.045% on Kuru, so it keeps less than this table
cargo run --release -p truefill-host --example proof -- run --root "$PWD/weth" --python "$PWD/.venv/bin/python" --market kuru/WETH/5m \
  --days 2026-12-08..2026-12-14 --sizes 100,1000 --long-only --limit-bps 100 --out weth.json
cargo run --release -p truefill-host --example proof -- table weth.json
```

## Built on Monte

Monte is an open-source Rust and Python framework for recording market data and running queue-accurate order book
simulations (Apache 2.0, `github.com/monad-xyz/monte`). Truefill puts a desktop window on top of it for people who
write bots on candles:

- **True fill is Monte's order book simulator.** A bar test says when a bot placed its orders. Truefill replays the
  recorded order book of those seconds through Monte's `OrderBookExchangeSimulator` (queue position, latency to the
  venue) and shows what each order would have paid. The true fill prices come out of Monte, with one exception: where
  the book is there once a second (Bring trades, `--fill`) a stop gets the worse of the two books around it, and Truefill
  works that out itself.
- Monte is used as a library, its code unchanged, pinned at one commit in `crates/fill/Cargo.toml` (`monte-simulator`,
  `monte-core`, `monte-engine`, `monte-execution`, `monte-feed`). One file drives it: `crates/fill/src/sim.rs`.
- The simulator also asks its crate of venue connections, `monte-venues`, for five functions of price arithmetic.
  Truefill has connections of its own and uses none of that crate's, so it builds that one file only:
  `crates/pool-math`, an exact copy with its licence beside it. `scripts/check_pin.py` compares the copy with the pinned
  commit.
- What Truefill adds around it: candles from five venues and funding from four, kept on your disk, a bar engine with
  stops, takes, fees, funding and leverage, the indicators, bots as plain Python files, the tester's screens, paper
  trading, and the recorder that turns a venue's public stream into the recording Monte replays.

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
  py -->|"a maker bot's quotes"| fill

  host --> core
  live --> fill
  fill --> monte["Monte<br/>order book simulator"]

  data -->|"HTTPS, public data"| venues[("Lighter, Hyperliquid,<br/>Binance, OKX")]
  live -->|"WebSocket, public data"| venues
  data -->|"HTTPS: its own candles, and the book read from<br/>Monad's public RPC, past days and live"| kuru[("Kuru<br/>(on Monad)")]
  data -->|"HTTPS, once a day:<br/>is a newer Truefill out"| github[("GitHub<br/>Truefill's releases")]
  data -->|"HTTPS: Hyperliquid's older candles,<br/>and a bot you publish"| chord[("getchord.xyz")]
  host --> disk[("The app's data folder")]
  data --> disk
  live --> disk
```

Most crates also use `truefill-core` directly (the table below says who uses what); the drawing leaves those
arrows out to stay readable.

During development the same host is also served over HTTP on `127.0.0.1` by `truefill-dev`, so every screen can be
opened and clicked in a browser. A screen that works through that bridge works in the app, because both call
`dispatch` and nothing else. The bridge is never shipped.

### The parts

| Part | What it owns | Uses |
| --- | --- | --- |
| `crates/core` (`truefill-core`) | Rolling maths over series, the indicator registry and what each draws, the nine order book indicators, rules and votes, the bar engine and its statistics, the dataset and recording formats as bytes. No I/O, no clock, no threads: the same input always gives the same output | serde |
| `crates/py` (`truefill._core`) | The compiled half of the Python library: holds one market's bars, runs a bot over them with the core's engine, computes every indicator with the code the chart draws, and holds the quoter a maker bot quotes through (`maker.rs`). PyO3, abi3, Python 3.10 and later | core, fill |
| `python/truefill` | The public library: `Bot`, `Maker`, `Param`, `Indicator`, every indicator by name, rule helpers, the worker, the command line, and the library's description of itself (`truefill.api()`, `truefill.docs()`) | `_core` |
| `crates/data` (`truefill-data`) | One client per venue, the store on disk, downloads page by page, gaps, the archive of old Hyperliquid candles, OKX's daily order book files, Kuru's book rebuilt from the chain, a past day or as it changes, Truefill's own releases on GitHub (`release.rs`), a bot you publish (`publish.rs`) | core |
| `crates/live` (`truefill-live`) | One market's order book and trades over the venue's public WebSocket (or, for Kuru, followed on the chain by a follower the host hands in), recordings of them, and taps that hand every event to a reader (paper market making) | core, fill |
| `crates/fill` (`truefill-fill`) | True fill: a test's orders priced on a recording, where the difference went, what a recording holds and its picture, venue messages into events. Paper market making: a quoting rule, or a maker bot, whose resting orders the same simulator fills | core, Monte |
| `crates/pool-math` (`monte-venues`) | One file of Monte's venue crate, copied exactly, in place of the whole crate | monte-core |
| `crates/host` (`truefill-host`) | Everything the window can ask, behind `dispatch(cmd, json)`: one file per area in `src/cmd/`, the pool of Python workers, long jobs, the bell, the daily look for a newer version (`cmd/update.rs`) | core, data, live, fill |
| `crates/dev` (`truefill-dev`) | The host over HTTP on `127.0.0.1`. A developer tool | host |
| `crates/cli` (`truefill-cli`) | `truefill test`: a bot tested on a CSV of candles without the window; `truefill fill`: trades priced on a real order book | host |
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
  `publish`, `quote`, `bring`, `files`, `report`, `update`.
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
  and stdout), so a helper file is read again for every test and nothing one bot changes reaches another. A test runs on
  the code and the candles it began with to its end, and a saved one is never written over by one that came out another way. A process that
  hangs or dies is killed; the app only ever waits with a limit (30 seconds for a run from a click, longer for a job).
  When the app quits or crashes, its bots' processes end with it.
- **A bot has your rights.** It runs with full access to your Mac, and reading its numbers already runs its file. So the
  app asks before it opens a `.py` file from the disk and, once for each file while the app is open, before it saves more
  than a short line of code pasted into the editor. A file you put into
  the bots folder yourself is not asked about: it runs when the list of bots is shown.
- **A file may have any name.** Python's own modules come before the bots folder, so a bot saved as `token.py` does not
  stand in for the module Python itself needs. A helper file called `signal.py` is still the person's for the bot that
  imports it; where Python has to keep its own (`json`, `math`), the error names the file that was passed over.
- **A mistake in a bot is an answer, not a failure**: `{error: {type, message, line}}`, which the editor shows as
  "Line 18" and a sentence.
- **A bot only ever sees closed bars.** The session keeps a cursor at the bar about to open; a series reads up to the
  bar before it.
- **A test is three runs** of the same bot: the whole range, the stretch you tuned on, and the last days kept
  unseen (100 by default). The host adds what the Report shows next to them: holding the coin instead, months, where
  the money went, the four checks.
- Optimise is the same run over a grid of one or two parameters, as a job. Compare reads two saved tests, and
  calls neither the better one when their deposit, leverage, fee or funding differ. Replay plays a saved one, or runs
  the bot once.

### The bar engine's contract

Every test, every optimise run and every paper bot moves money through one file, `crates/core/src/engine.rs`:

- a bot decides when bar `i - 1` has closed; what it placed fills at the **open of bar `i`**;
- a size is an amount in USD or a share of the balance at the moment of the fill, times the leverage of the test;
- the taker fee is paid on the notional at entry and at exit;
- inside a bar a stop is checked before a take; a stop fills at the worse of the open and the stop price;
  the Report counts the trades whose last bar reached both, and says how much more they would have made with the take first;
- funding is paid at the close of every bar a position is open, on the notional at that close;
- a position still open at the end is closed at the last close;
- leverage and "charge funding" are settings of a test, not of a bot (1x and on by default). A loss that reaches the
  whole balance is a `Liquidated` trade, and nothing opens after it: also when a bar opens far beyond that price and the
  bot had a close waiting there, and when funding takes the last of it. An order whose two fees the balance can not pay
  is not opened. So an account never ends below zero. A real venue closes a position earlier, at its maintenance margin,
  so a test can carry on where the venue would have ended it;
- one position at a time, never added to: an order on the side already held does nothing. Every order is counted (`orders`:
  asked, held, unpaid), and where the balance had money for more, as in a grid, the report says that it did nothing;
- the worst drop is counted at the closes of the bars, from the highest of them, and the deposit is its first high. A drop
  inside a bar can have been deeper;
- the Sharpe ratio looks at the account every 24 hours by the clock from the first bar on, 365 days a year, on every
  timeframe. A day without a candle is a day without a change.

### How true fill works

A candle test fills every order at one price. True fill asks what the same orders would have paid.

1. **A recording.** `truefill-live` writes what the venue's public stream sends for one market: whole books, level
   changes, public trades, in the order they arrived. For OKX a past day can also be read from the venue's own daily
   files into the same kind of recording. OKX and Binance mark the trades that filled an order their public book never
   shows; a recording keeps the mark. Such a trade changes nothing for an order resting at its price or behind it; one
   that offers a better price is filled, up to the size of the trade, and nothing is left ahead of it. Kuru's order book
   lives on Monad. Kuru has a stream of it, and Truefill follows the chain instead, as it changes. Any past day of it is
   read from the chain the same way: the book at a block, then every order rested, removed or filled, block by block
   (see below). A recording made here holds the 20 best prices a side on Binance and Hyperliquid: an order that needs
   more is called too thin. On Binance those 20 prices held less than $10,000 on 44 of the 130 contracts looked at (one
   look, 31 December 2026). On Hyperliquid the deep part of a recorded book can be up to 18 seconds old. Counted on 12
   coins in December 2026, about 7 of 100 orders of $10,000 were called too thin although the venue's book held them:
   none on ETH, 18 on WLD.
2. **The orders.** For every trade of the test that falls inside a recording:
   - the entry is a taker order decided at the open of the entry bar, reaching the venue `delay` ms later;
   - a stop exit fires at the first public trade at or beyond the stop level, then a taker order. Lighter and
     Hyperliquid use their mark price for this, which a recording does not have. Kuru has no stop orders: your bot has
     to send the sale itself, and true fill sends it at the first trade at the level;
   - a take exit is a limit order resting at the take price from the entry's fill on, keeping its place in the queue;
   - any other exit is a taker order at the open of the exit bar, or at its close when the test ended there. A
     liquidation goes like a stop.

   A stop that no trade reached before its bar was over, and a take that did not fill by then, has no price, and the
   check says which.
3. **The venue.** Each order is given to Monte's order book exchange simulator, which is fed the recording in its
   own order. An order takes the best level, then the next, until it is filled. When a bot turns around, the close and
   the new position need the same side of the book at the same moment: the close goes first, the new one gets what is
   left. An order the book cannot fill whole is not made, and the check counts its trade as not priced. If it was the
   close of a turn, the new position is not opened either. Fees are computed by Truefill.
4. **The answer.** True net against candle net, split into three parts in USD: `delay` (the price moved between the
   decision and the venue acting), `stop` (a stop's fill against its level), and `book` (spread and depth, and a
   take order's better price).

**A price limit** can be set on the screen; it is off unless you set it. An order then fills up to that far past the
close of the last candle the bot knew (a stop: past its own level), whole, or not at all. An entry that is refused is
not made. A close is sent again, once more at the same limit and once at twice the limit, and the same at the open of
every next bar, until it is filled; the bot opens nothing before that. A take is a limit order already and stays as it
is. What was not made is in neither figure, and the check says how many trades that is and what the candle test booked
on them. The Report does not count a check under a limit when fewer than half of the trades were made.

**Trades filled far away.** When a fill was 5% or more from the candle test's price, the check counts the trade by itself
and shows the answer without those trades beside the whole answer, on the True fill screen and in the Report.

A recording can be a day of a busy market, tens of millions of events, and a trade can be held for days. The check
reads a recording two minutes at a time; a test holds that answer equal, bit for bit, to the check on the whole
recording at once.

### Trades of another tester

Bots, "Bring trades" takes the list of trades a test wrote, not the bot:

| Tester | The file |
|---|---|
| backtesting.py | `stats._trades.to_csv("trades.csv")` |
| Freqtrade | the `.json` inside the zip in `user_data/backtest_results` (one strategy) |
| vectorbt | `pf.trades.records_readable.to_csv("trades.csv")` |
| Truefill | Report, Export report |
| TradingView | the list of trades of its Strategy Tester, as a CSV. In English: the headings are read |
| Any other | a CSV with `entry_time, entry_price, exit_time, exit_price, size`, and `side`, `profit`, `fee`, `funding` (above zero when it was paid), `reason`, `symbol` if you have them. The size is in coins, not in dollars or contracts. The profit may be before or after the fees: Truefill sees which from the sums and says how it read it. Without `side` a size below zero is a short, every other trade a long |

The file is read as data and nothing in it is run. It can be 64 MB and 20,000 trades at most. Lines that can not be read
are left out and counted, and the first is named with its reason. What the file does not say is asked: the market, and
the clock its times are in. The clock is first looked for in the candles, and you can change it.

Then Truefill finds out whose prices the test used. On the candles a test ran on, an order at the market has exactly the
bar's open (or its close: vectorbt does that). So your entries are compared, to the last digit, with the candles of
OKX's and Binance's perpetuals. A venue counts as found when 95 of 100 of the newest entries match (32 are compared,
eight at least), and the other venue does not fit as well. A position that was closed in parts is one entry. A test made
on another venue, or on spot prices, is not priced yet, and the screen says so. Two kinds of list are not compared, and
are priced on OKX's book wherever they were made: one whose times are exact moments, not bars, and a report of Truefill.
If every entry is the same distance worse than the open, you are asked whether your test added slippage.

The trades are priced on OKX's perpetual of that coin. Your Mac reads the order book OKX publishes, a file a day, and keeps
none of them. From 1 Nov 2025 on it is the lighter file, with the book once a second; before that the full one. Then:

- A trade whose day OKX does not have, or whose moment lies in a hole of the book (more than 30 seconds without a line), says
  so and gets no figure. It is in no sum.
- A file names the bar a trade opened in, not the moment. An entry with exactly its bar's price filled there. Any other
  opened inside its bar, by a stop or limit order, at a moment the file does not give: it is not priced, its row says
  "Opened inside its bar" and it is in no sum. When more than one in twenty of the entries compared is like that,
  nothing of the list is priced.
- The reason of an exit is read as MetaTrader, cTrader, Freqtrade, vectorbt, NinjaTrader and people write it: `sl`, `[sl
  1.0834]`, `s/l`, `StopLoss`, `trailing_stop_loss`, `TP1`, `so: 49%`. A reason with a word Truefill does not know is
  read as a stop when it also says stop or trail. Else it is not guessed: its trade is priced only when it left where
  the test's own orders fill, else the row and the screen name the word.
- An exit in a bar that opened and closed at its price is read from the list's other exits: at the open or at the close,
  where they are. When they show neither or both, it is not priced. Nor is the last exit of the list when they are at
  the open: it may be the end of the test.
- A stop on the better side of its bar's open was moved there within the bar, at a moment the file does not give. It is not priced.
- An exit whose reason the file does not give is read the same way: at the open of its bar when it has exactly that price,
  else as the stop or the take it was. The close of the bar is different: on a coin with few prices a stop or a take lies there by
  chance. So an exit with that price counts as sold at the close when the
  file gives another reason than a stop or a take, when it is the last of the list, or when more exits are there than
  chance explains. Two things are counted: all exits, and those at a price the trade had been beyond in an earlier bar, where a
  waiting stop or take would have filled. Where the count leaves a doubt, those exits are not priced, and neither is any single
  one at a price the trade had been beyond. An order sent at the moment such an exit may have been, on the same side of the book,
  is priced only when it makes no more than 0.02% of difference which went first. In a file without reasons a few
  exits are still read wrong: a sale at the close taken for a stop or a take, or a real stop or take that lay at the close
  priced as a sale there. The page of the result says so. A file with reasons has neither.
- Rows with one entry are one order, and so are rows that leave together: the book is walked for the whole of it, and each row
  gets that price. Stops at different prices that one trade of the market sets off together share the book too: the one reached
  first goes first, the next gets what is left.
- A stop or a take that did not fill on OKX in its bar is counted apart, with what your test booked on it: OKX never got to
  its price, or it was reached and not filled, or only a part was filled. It is not filled later instead, because the next
  trades of your file take the position for closed.
- The lighter file is near the full one, not equal to it. While the price runs, one order can be well off; the sum of many is
  closer. A trade that one second moves by more than 5 bps says "about", and "Price it exactly" reads the full file of its day.
- Stops are the weak side of the lighter file, because a stop fills while the price runs. So a stop gets the worse of two books:
  the last one before it and the first one after it. A few stops still come out too good and a few more too harsh. A stop whose two
  books are more than 5 bps apart says "about"; not all of those that are too good do, because both books can be. Over many
  trades this mostly evens out, so trust the total more than any one trade.
- A stop or a take is looked for from the start of the bar it closed in: a file gives a moved stop's last price only.
- The fee is the one in the file. A file without fees is priced without them, and the screen says it.
- Funding counts only when the file has it: Freqtrade's, a report of Truefill, or a column `funding`. Else none is in
  the real fill.
- A price its candle never had is shown as "too good" and not priced: the test may read ahead.
- A list made on Binance's prices is priced on OKX's book too. It says what the orders would have paid on OKX.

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
   where a venue's stream is broken after 5. The book of a mark is written before any change that comes after it.

Measured on 17 Dec 2026: rebuilt this way the book was the chain's own at every check over 15 minutes of WETH and a
whole quiet day of MON (288 checks, 31,500 logs, not one level off); on a busy day of MON in November (1.34 million
logs) 110 levels were set in 286 checks. A block's time is its second from the chain and its place in that second
from Monad's steady pace (about 302 ms a block), so a time is off by less than a block. A quiet day takes about a
minute and a half to read, a busy one under three.

**Before 0.1.4** (0.1.0 to 0.1.3) the book of a minute mark was written after the next change of the book had been
applied, so an order sent on the minute, as the first order of every bar is, met the book of just after that change:
seconds later on a busy market, minutes on a quiet one. Found on 22 Dec 2026 with a public EWYx buy of $4,358: true
fill said 128.0025, the order paid 127.8115, the price of the contract's own book of the block before. At the 96 opens
of 15 minute bars of 21 Dec 2026, a $1,000 buy or sell was priced wrong on MON 156 times of 192, by a median of 6.2
bps (15.7 at most), on WETH 17 of 192 (0.4, 1.2 at most), on cbBTC 38 of 192 (0.7, 2.0 at most) and on EWYx 91 of
184 (3.1, 10.0 at most), too good about as often as too bad. A day kept on the Mac before then is written again once
from its own events (a file `minutes` in the market's folder names the days that are right); nothing is read from
the chain again.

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

- One fetch per market per bar, 3 seconds after its close (10 on Binance, whose last trades come in later) and again when it
  is not there yet, however many bots share the market. Never the bar that is still forming.
- What a person does by hand (Pause, Resume, Close position) is a list on the bot that the tester is handed with
  every run. It is replayed, never patched in. A press counts from the last closed bar: a bot that still has bars to
  take in runs those first, and Stop waits for them too.
- A paper bot is compared with a saved test of the same numbers, deposit, leverage, fee and funding: the one that was
  the newest when it started, else the newest there is. Without such a test the screen says what differs.
- Paper bots resume when the app starts, and while one runs, closing the window hides it and the app stays in the
  tray.
- Nothing here places, signs or sends an order anywhere.

### How paper market making works

A quoting rule keeps a bid and an ask around the mid; a maker bot of your own (a Python class, `Maker`) can choose
the quotes instead. Either runs on the simulated venue true fill uses, over a recording (`quote.test`, a job) or
forward on the live book (`quote.start`, a quote bot on paper). Every way hands the same `Quoter`
(`crates/fill/src/quote.rs`) the book's events in order, and it answers the same whichever way they come.

```mermaid
flowchart LR
  rec[("A recording<br/>tapes/")] -->|"two minutes at a time"| q
  feed["A live feed<br/>truefill-live"] -->|"a tap: every event,<br/>from the whole book on"| q
  q["Quoter<br/>truefill-fill, quote.rs<br/>the rule: a bid and an ask"] -->|"quotes that only rest,<br/>cancels"| sim["The simulated venue<br/>sim.rs: Monte's level queue"]
  sim -->|"rested, refused,<br/>gone, filled"| q
  q --> answer["The answer<br/>fills, inventory, cash, profit,<br/>markouts, time quoted"]
  answer --> disk[("quotes/")]
  rec -->|"the same pages, as bytes<br/>over JSON lines"| w
  feed -->|"what the tap heard,<br/>every 200 ms"| w
  subgraph w["A maker bot's own Python process"]
    qb["The same Quoter<br/>truefill._core, maker.rs"] -->|"on_book(book), when it may act"| bot["Your Maker class"]
    bot -->|"the quotes it wants"| qb
  end
  w --> answer
```

- **The rule.** Each quote sits the half spread from the centre (bps of the mid, or ticks of the book), rounded away
  from the centre onto the book's own price step and never at or through the other side's best price. The centre is
  the mid, moved against what is held by up to the skew when the limit is reached. A quote is the size (coins, or
  dollars at the mid), or what is left below the most to hold. Every refresh of the stream's own time the quotes are
  looked at again: one still at the right price keeps its place in the queue, any other is cancelled and a new one
  sent. Bid only or ask only quotes one side. While the two sides of the book stand more than 2% apart, or one is empty,
  there is no mid: the rule sends nothing, takes back what it has at its next look, and what is held is worth the last
  price (the last mid, or a public trade since).
- **A maker bot.** A class that extends `Maker` and writes `on_book(self, book)`: it sees the venue's book (best
  prices, levels, the price step, the public trades since it was last asked) and its own state (`self.held`,
  `self.cash`, `self.pnl`, `self.quotes`), and answers the quotes it wants resting, up to 20 a side, or `None` to
  leave them. It is asked only when it may act: every `refresh_ms` of the stream's own time, at a moment one of its
  quotes filled and at a moment the best bid or ask price moved (each can be turned off). Its quotes go through the
  same venue the same way: a quote already at a wanted price keeps its place, any other is cancelled, a new price is
  sent; a bid is rounded down onto the step and an ask up. The bot runs in a Python process of its own, which holds
  the quoter (`truefill._core.Quoting`, the same Rust code): the host reads the recording, or the live tap, and hands
  over the events a page at a time as the recording's own bytes, so nothing crosses the pipe per event and the bot is
  called in the same process as the quoter. A bot on the live book runs a copy of its file made when it started
  (`quotes/<id>.py`). A mistake in it stops the run with the line it is on; what it printed is kept with the run.
- **The venue.** One simulator for the whole stretch, fed every event once. A quote is a limit order that only rests:
  it reaches the book after the venue's delay and is refused there if it would take at once. It joins the back of
  its price's queue (what trades at its price takes what was ahead first; a drop no trade explains is a cancel,
  mostly behind it) and fills when trades reach it or the book moves through it. The place in the queue is an estimate:
  a public book says how much waits at a price, not who left, so a real order can fill sooner or later. A cancel takes
  its own delay, and the quote can fill until it lands. The wait counts from the venue's own time stamp, so it is not the
  whole way to the venue and back. On Lighter a Standard account may send 40 new orders and 40 cancels a minute: a run does
  not hold to that. The delays a run starts from: Lighter 50 ms for a quote and
  350 ms for a cancel (its standard account holds cancels 300 ms and lets an order that only rests straight through),
  Kuru 400 and 400 (each is a transaction), the others 100 and 100.
- **The fee.** The maker fee is a setting. It starts at the venue's base account: Lighter's standard account 0,
  Hyperliquid 0.015%, Binance and OKX 0.02%, Binance's contracts on stocks, metals and currencies 0. Kuru sets its fees per market on the chain, and they are read there
  (`fee_from: "chain"`): the market's own `makerFeePps()` and `takerFeePps()` are caps (1% on all ten markets), and
  its AccountCore's `effectiveSpotMakerFeePps` and `effectiveSpotTakerFeePps` give what an account with no fee tier
  of its own pays: 0.015% on a resting order and 0.045% on a taking one (read on four markets, 31 Dec 2026), the taker
  fee of a Kuru run included. A run over days before 22 Dec 2026, when they were 0.01% and 0.02%, takes today's rates
  too. When the chain can not be read the run starts at 0.015% (`venue`). Most resting orders on Kuru's books pay 0 (12,424 of 12,425 read on four markets): their makers have
  tiers of their own, which a person can set (`set`).
- **The answer.** Every fill (time, side, price, size, fee, the mid before it, what was held after it), the inventory
  and the profit over time, cash, fees, and the profit marked to the mid in three parts: the spread earned (each fill
  against the mid before it), what holding the inventory made as the price moved, and fees. Funding on what is held is left
  out. Next to it the profit at
  the touch (what is held valued at the bid when long, the ask when short) and the book's spread at the end: a book
  whose side has emptied puts the mid far from any price a trade could happen at. Markouts at 1 s, 10 s and 60 s
  (the mid then against each fill's price, for its side, weighted by the fill's dollars), and the share of the time
  a quote rested on each side. The newest 2,000 fills are listed; the totals count every one.
- **Holes.** More than 5 s without an event (65 s on Kuru) is a hole: every quote is taken as gone, the venue starts
  again from the book after it, a markout that falls inside it is not known, and its time is left out of the shares.
  Days without a recording are such a hole: they are not in the time, but what is held over them is in the profit.
  A quiet market is no hole on Hyperliquid: it sends its book about twice a second whether it changed or not, and the
  recording says so once a second. Binance, OKX and Lighter send a change only when there is one, so more than 5 s in
  which nothing changes there is taken as a hole, and a quote or an order in it gets no fill. Recordings made before 0.1.5 do not, so on a quiet Hyperliquid
  market some of their holes are only silence (22 Dec 2026: 15 of 15 on AAVE, LINK and DOGE in 27 minutes).
- **One trade, one time.** Hyperliquid sends a block's book first and the block's trades just after, both with one
  time, and the book already shows them. Read there, the trades go in first, or the queue in front of a quote would
  lose the same coins twice. Up to 0.1.4 it did, for 120 of 871 trades. Lighter lists the trades of one moment
  newest first, and a liquidation twice: they are read by their number, each once. Up to 0.1.7 they were read as listed,
  and a quote was filled by coins that others ahead of it had taken; recordings made by those versions are turned around
  as they are read, but a liquidation stays in them twice. Every other venue's events stay in the order they came.
  Lighter's book does not show a trade yet when it is printed, and Kuru's order inside a block is known.
- **Against the venue's own answers.** `crates/fill/tests/orders.rs` asks about 76 resting orders other people had at the
  best price of AAVE on Hyperliquid: all 76 fill or do not fill as they really did, 26 of the 30 fills come within a
  second of the real one and the other four 4 to 11 s late (docs/real-orders.md says what this does not cover). The
  recording is not in the repo, so the test runs only where `TRUEFILL_ORDERS` names it.
- **Paging.** A test reads the recording two minutes at a time (a busy day is tens of millions of events).
  `crates/fill/tests/quote.rs` holds the answer equal, bit for bit, to the answer on the whole recording at once and
  to the same events handed over in chunks, as a live feed does, for the rule and for a maker bot;
  `crates/host/tests/maker.rs` holds it for a Python maker bot through the app, pages of 1 s, 7 s and an hour.
- **Live.** A quote bot holds a tap on the market's feed (`Feed::tap`: the events a recording gets), taken when it
  starts. It takes them in every 200 ms, shows its answer every second and writes it to `quotes/<id>.json` at a new
  fill and every 10 s. A bot that was on when the app closed goes on when it opens: the time between is a hole, and
  what rested is gone (a maker bot starts again from its class: what it kept on `self` is not kept). A tap that falls
  a million events behind starts again from the whole book, and that is a hole too.
- **The limit.** Near the rule's most to hold a quote gets smaller, and at it none is sent on that side, valued at the mid
  when the quote is sent. It never sells what is held: coins bought cheaply that doubled are worth twice the limit. A maker
  bot has no limit but its own code.
- Nothing here places, signs or sends an order. A quote only ever rests on the simulated venue.

Measured on 17 Dec 2026 (UTC): a quote bot on Lighter SOL for five minutes, and a test over the same five minutes of
a recording made beside it, gave the same answer fill for fill. Five minutes of that market (51,020 events) test in 30 to 40 ms; a whole day of Kuru MON read
from the chain (14 Dec, 358,977 events) in 0.15 to 0.2 s. That day Kuru's MON book stopped at 22:34 with its best ask
at 0.0204 against a bid of 0.00715: marked to that mid the default rule lost $1,102, at the touch $1,723.

Measured on 18 Dec 2026 (UTC), with Kuru's fees read from the chain: the same Kuru MON day quoted by a Python maker bot
(the guide's LeanQuoter, asked 20,240 times) takes 2.3 s, about 150,000 events a second, against 0.5 s for the rule.
On the live book, Kuru WETH for six minutes and MON for eight, the rule and two Python maker bots each gave the same
fills as a test over a recording made beside them. On MON every figure of the
answer was the same too (9, 1 and 2 fills over 478 s); on WETH all but the last 1.75 s, which the recording, stopped
before it was closed in order, did not say it held (fixed).

### Market data

| Venue | Markets | Default taker fee | History from |
| --- | --- | --- | --- |
| Lighter | perps | 0.028% | 17 Jan 2025 |
| Hyperliquid | perps | 0.045% | 1 Jan 2023 on 1d, the others later (below) |
| Binance | USD-M futures | 0.05%, on stocks, metals and currencies 0.04% | 8 Sep 2019 |
| OKX | swaps | 0.05% | 25 Feb 2022 |
| Kuru (Monad) | spot against USDC: MON, WETH, cbBTC, XAUt0 and the stock tokens NVDAx, SPYx, TSLAx, QQQx, EWYx, ANTx | 0.045% | 15 Oct 2026 (ANTx 17 Nov) |

- 0.028% is the taker fee of Lighter's Advanced account. A Standard account pays 0% and its taker orders wait 300 ms, as
  counted here: set the fee to 0% in Settings if yours is one.
- Binance's contracts on stocks, funds, metals and currencies (its TradFi Perps, about a third of its list) cost a regular
  account 0.04% on a taking order and nothing on a resting one: an offer since 31 March 2026 that Binance can end any day.
  Tests, true fill, Paper and Market making take it once the market list was read by 0.1.8 or later. A test has one fee, so
  days before that take it too. A fee you set for Binance in Settings holds for all its contracts.
- Six timeframes: 1m, 5m, 15m, 1h, 4h, 1d. Each is kept as it was downloaded.
- One client per venue (`crates/data`): blocking calls, one request at a time per venue, paced below what the venue
  allows. Binance bans an address after bursts, so the client keeps to 2 calls a second and never retries inside a ban.
- A download fetches what the store lacks, page by page, so a cancel or a crash keeps what arrived.
- **Funding has one rule.** A payment belongs to the bar that closes when the venue charges it, on every venue and every
  timeframe. A longer bar holds all payments inside it, added up: 24 on a day of hourly funding.
- **Stocks.** The candles are the plain prices, so a test counts a stock split, or a rebase of a contract on a company
  that is not listed yet, as a price move. The Report names the day. Dividends are counted on Binance only so far.
- **Only closed bars are history.** No test trades the bar that is still forming, and paper never takes it in.
- Hyperliquid serves only its latest 5,000 candles. Truefill's archive has older ones: 4h from 11 Jun 2024, 1h from 26 Feb
  2026, 15m from 1 Aug 2026, 1m and 5m from 18 Sep 2026.
- Kuru's candles are its own (its data API, no key): the trades of its book only, a flat candle for a minute without
  a trade, 5,000 a call. It makes 1m, 5m, 1h and 1d; 15m and 4h are made here from its 5m and 1h. Spot: no
  funding, and no short (Status and limits). Its taker fee depends on the taker's tier:
  0.045% for an account with no tier of its own since 22 Dec 2026, 19:04 UTC (the market's AccountCore), the default
  here. Before that it was 0.02%: set that in Settings for a test of older days, because a test has one fee.
  Before 18 Dec 2026 the app read those trades as ten times as much and started Kuru at 0.095%.
- A CSV of candles can be imported as its own market. It has no funding, and whatever needs a venue (update, order
  book, true fill, paper) says so in a sentence.
- The app ships with one market so it works offline on first launch: SOL on Lighter, 1h, 400 days, the venue's own
  bars and funding.

### Live books and recordings

A feed is one connection on its own thread: it keeps the book as the venue last described it and the latest trades,
connects again when the line drops, and, while a recording is on, writes every event to a file.

- The file is blocks of events, deflated, with a whole book every few minutes so a reader that wants an hour out of
  a week starts at the nearest such block. A file cut in the middle (the app was killed) reads up to its last whole
  block.
- A recording that stopped or could not start is tried again every minute. Until it runs, the screens say "Not recording"
  with the reason, and the bell says it once.
- A recording is only what the venue sent. No account, no key, nothing about the user.
- The nine order book indicators (heatmap, walls, trade bubbles, spread, imbalance, depth and the rest) read a
  recording, not candles.

### What is on disk

Everything lives in one folder (`~/Library/Application Support/xyz.truefill.app` on macOS). Only the name you typed under
"By" in Publish is kept by the window itself. To keep or move your work, copy the whole folder, not parts of it.

```
bots/                     your bot files (.py)
indicators/               your own indicators (.py)
data/markets/{venue}/{symbol}/{tf}.bars      48-byte records: time, open, high, low, close, volume
data/markets/{venue}/{symbol}/funding.bin    16-byte records: time, percent
data/markets/{venue}/{symbol}/x_{key}{tf}.bin  figures of another venue for one timeframe: open interest, long/short, ...
data/markets/{venue}/{symbol}/figures_{tf}.json  what was asked of whom, and why there is none
tapes/{venue}/{symbol}/{start ms}.tape       an order book recording
tapes/{venue}/{symbol}/{day ms}.day.tape     a day read from the venue's own files (OKX) or from the chain (Kuru)
tests/                    the newest 500 saved tests and their list
optimise/                 the last search of each bot
fills/                    the last true fill check of each bot
brought/                  each list of trades you brought: `<id>.list.json` its trades, `<id>.json` what they cost on the real book
paper/                    each paper bot: its state and its own copy of the code (`<id>/` when it imports files of yours: all of them)
quotes/                   market making: the newest 20 tests on a recording, and each quote bot on paper until you delete it
combine/                  your rules on Combine
cache/                    markets as .tfd files, handed to a bot's process (`run-*`: the candles and code one run holds on to)
settings.json             the look, the defaults of a new test, the chart
notifications.json        the bell
alerts.json, crossings.json  your alerts
published.json            the private key of each page you published: do not share it
exports/                  what you exported
```

A few more small files hold what the app needs to go on.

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
- **There is no account.** Nothing to sign up for, no key to keep.
- **Requests carry nothing about the user**: a generic `User-Agent`, no cookies, no key. Only a bot you publish sends its
  page's key and the name you gave.

## Tests

| What | Where | What it holds |
| --- | --- | --- |
| Golden figures | `cargo test -p truefill-core` | Every indicator, the engine, the 12 ready-made sets and the 136 squares of Pairs equal the design's reference maths to 1e-9. MaCross 15 / 140, stop 2%, take 4% on the sample is +$5,066.73 in 118 trades |
| Worked out twice | `python/tests/test_second.py`, `second.py` | A second engine, written from the contract above and sharing no code with the first, gives the same trades, account, worst drop and Sharpe: every starter, 160 bots that do anything at any time, on 1h, 4h and 1d, with holes in the candles. Candles cut off at some bar change nothing before it. Every indicator reads the same at a price a million times smaller, and points the way its sentence in the reference says (15 s) |
| True fill, twice | `crates/fill/tests/second.rs` | 2,000 random orders against a book kept apart: never better than the book of the moment, never more than was there, the whole delay counted, dearer only by the coins trades had just taken |
| Unseen days | `crates/host/tests/unseen.rs` | Optimise's search, the searched part of a test and the partners Pairs names are the same when the candles end where the unseen days begin; what a person chooses by (Code, New bot, Combine, Compare, the Report's sliders) does not change when the candles of those days do, whatever number is dragged; a figure that holds them says so; a test saved before 0.1.4 says what changed |
| No future | `crates/core/tests/no_future.rs` | Every indicator a bot may call, computed on the whole data and on its first bars only, gives a bot the same lines, figure and direction |
| Hours are hours | `crates/core/tests/hours.rs` | A value an indicator calls "Hours" is the same on 15m, 1h and 4h bars at the same close |
| Starters | `crates/host/tests/starters.rs` | Each of the 37 starter bots runs on the sample without a mistake and trades |
| Saved tests | `crates/host/tests/saved.rs` | A saved test stays what it was: changed code, its own file or a helper file beside it, makes another test; a run goes on with the code and the candles it began with; the wall of starters holds one set of candles |
| Paper | `crates/host/tests/paper.rs` | Pause, Resume and Close by hand, replayed, equal a plain test; a helper file changed later changes no paper bot |
| Alerts | `crates/host/src/cmd/ind.rs` | Every indicator with an alert rings both ways on the sample, and at the bar its words say. The eleven that read other venues' figures have none |
| Orders of one moment | `crates/fill/tests/together.rs` | A reversal, and a position closed in parts, use the book up once: prices worked out by hand, and the same one trade at a time as all at once |
| True fill in pages | `crates/fill/tests/paged.rs` | The check a stretch at a time equals the check on the whole recording, bit for bit |
| Market making | `crates/fill/tests/quote.rs`, `crates/fill/src/quote.rs` | A quoting rule, and a maker bot, over three recordings, whole, a page at a time (40 ms to an hour) and in chunks as a live feed hands them over, gives one answer bit for bit; the queue, refused quotes, cancels that take time, the limit, holes, a bot that goes on after a restart, a maker bot asked on fills and touch moves, its mistake |
| Maker bots | `crates/host/tests/maker.rs`, `python/tests/test_api.py` | A Python maker bot through the app, read in pages of 1 s, 7 s and an hour, gives one answer; its mistake stops the test at its line; every maker bot of the guide quotes and fills, whole or in pieces |
| Self-check | `crates/host/tests/check.rs`, `crates/host/src/check.rs` | What a packaged app proves before it ships (`--self-check`), with its own Python and no network: the golden figure, and the built-in rule (1,003 fills, -$698.68) and a Python maker bot (270 fills, -$87.93) quoting on twelve minutes of a written order book. The release scripts stop when it fails |
| The library | `python/tests/test_golden.py`, `test_api.py`, `test_names.py` | The Python library against the design, and its description of itself: every name has its sentence, every whole bot of the guide runs, and a bot or a helper file may have any name |
| Every screen | `scripts/screens.ts`, `crates/host/examples/screens_seed.rs` | Every route of `app/src/app.tsx` (read when it runs, so a new screen is opened too) in headless Chrome through the development bridge, in the dark and the light theme, on a new data folder with every venue out of reach: a test of the starter bot, a paper bot holding a Lighter position, a recording quoted by the rule and by a maker bot. First launch opens Set up and Skip goes on. A screen fails on an exception, a console error, a failed request, an error answer of the host that is not a venue's, an empty main area, or a text it must show (the maker bot in Market making, "A maker bot" in Docs, "Place it yourself in Chord" on the paper bot). It clicks nothing that opens the browser. One screenshot per screen and theme |

Every one of them, with a summary, in one command (it makes the Python environment when there is none):

```
sh scripts/check_all.sh                # golden files, every Rust suite, the library, python/DOCS.md, the screens' types
sh scripts/check_all.sh --network      # also the tests that ask the venues and Monad's chain (a few minutes)
sh scripts/check_all.sh --app          # also builds the debug app with Python inside and runs its --self-check
sh scripts/check_all.sh --screens      # also every screen in headless Chrome (needs Chrome, Chromium or Edge; about two minutes)
```

Or one by one:

```
node golden/export.mjs                 # writes the golden files the Rust tests read
cargo test -p truefill-core -p truefill-data -p truefill-fill -p truefill-live -p truefill-host
.venv/bin/python python/tests/test_golden.py && .venv/bin/python python/tests/test_api.py && .venv/bin/python python/tests/test_names.py && .venv/bin/python python/tests/test_second.py
bun scripts/screens.ts [folder]        # every screen, both themes; screenshots into the folder (default target/screens)
```

## Build and run

Needs git, Rust 1.95 or later (from [rustup](https://rustup.rs)) and [uv](https://docs.astral.sh/uv/). The window also
needs [Bun](https://bun.sh) and Node 20.19, 22.12 or later. The commands here are for a Mac; the Windows app is built on
GitHub's Windows runner (below).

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
cargo run -p truefill-dev -- --root "$PWD/target/dev-root" --python "$PWD/.venv/bin/python" --port 4710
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

The image has an ad hoc signature only: it is not signed with a Developer ID and not notarised, so macOS asks
before the first start. `make_dmg.sh` is ready for both.

**Signing and notarising the Mac app.** Once, by the holder of the Apple account:

1. Join the [Apple Developer Program](https://developer.apple.com/programs/) (99 USD a year).
2. Make a "Developer ID Application" certificate (Xcode, Settings, Accounts, Manage Certificates, +) and keep it in
   the login keychain. `security find-identity -p codesigning -v` then lists
   `Developer ID Application: <name> (<team id>)`.
3. Make an app-specific password for the Apple ID (account.apple.com, Sign-In and Security) and store it for the
   notary tool: `xcrun notarytool store-credentials truefill-notary --apple-id <apple id> --team-id <team id>` (it
   asks for the password and keeps it in the keychain).

Then each image, after the build above (and the same with `TARGET=x86_64-apple-darwin` for Intel):

```
APPLE_SIGNING_IDENTITY="Developer ID Application: <name> (<team id>)" APPLE_NOTARY_PROFILE=truefill-notary sh scripts/make_dmg.sh
```

It signs every piece of code in the app inside out (the Python interpreter, its libraries, the library's compiled
core, then the app's binary, then the bundle) with the hardened runtime and a secure timestamp, runs `truefill test` and
`--self-check` on that copy, notarises and staples the app, makes the image, signs, notarises and staples it, and asks Gatekeeper
about both. Give the variables on that line only: Tauri's build reads `APPLE_SIGNING_IDENTITY` too.
`APPLE_ID`, `APPLE_TEAM_ID` and `APPLE_APP_PASSWORD` may stand in for the stored profile.
`APPLE_SIGNING_IDENTITY=- sh scripts/make_dmg.sh` signs the same way with an ad hoc identity and sends nothing to
Apple: it shows the app and its Python run under the hardened runtime (that image is not for downloading). Under the
hardened runtime the app's Python loads only compiled code signed with the app's Team ID: the standard library and
`truefill`, not a compiled module from outside the app.

**Windows (unsigned).** `.github/workflows/windows.yml` builds `Truefill_<version>_x64-setup.exe` on GitHub's Windows
runner: Python inside (`scripts/bundle_python.ps1`, the twin of `bundle_python.sh`), the NSIS installer, then it
installs that on the runner and runs `--self-check`, which must give the golden figure and quote on an order book
as pinned. Run it from Actions
(Windows, Run workflow): the installer is the run's artifact. With `release` set to a tag it builds that tag and puts
the installer on its release, or into a new draft release when there is none yet. Releases carry the Mac images only
until the Windows app has been tested on a Windows machine. On a Windows machine:

```
pwsh scripts/bundle_python.ps1
cd app; bun install; bunx tauri build --bundles nsis --config src-tauri/tauri.bundle.conf.json
```

There is no signing certificate: before the first start SmartScreen says "Windows protected your PC" (More info, Run
anyway). The installer needs no administrator, and fetches Edge WebView2 when Windows does not have it.

**The Python library on PyPI.** It is not there. A package called `truefill` on PyPI is not ours: do not install it.
What follows is for the day it is published: the library and the `truefill` command, not the app.
`.github/workflows/wheels.yml` builds the sdist and one wheel per system: macOS (Apple
silicon, Intel), Linux (x86_64, aarch64; manylinux2014) and Windows (x64), each for every Python from 3.10. Each is
installed in fresh environments with Python 3.10, 3.13 and 3.14 and must give the golden figure on the sample before
it is kept; the sdist is built from source and tried with Python 3.13.

Publishing uses PyPI's trusted publishing, so no token exists anywhere. Once, by the owner of the project:

1. Accounts on [pypi.org](https://pypi.org) and [test.pypi.org](https://test.pypi.org), with two-factor sign-in.
2. On each, Your account, Publishing, add a publisher: project `truefill`, owner `tuantqse90`, repository
   `truefill`, workflow `wheels.yml`, environment `testpypi` on TestPyPI and `pypi` on PyPI.
3. In this repository's Settings, Environments, give `pypi` a required reviewer (yourself), so an upload waits for a
   click.

Each version, after its changelog entry and version bump:

1. Actions, Wheels, Run workflow with publish `testpypi`. Then in an empty folder:
   `uv run --isolated --no-project --index-url https://test.pypi.org/simple/ --with truefill==<version> truefill test my_bot.py --data <file.tfd>`.
2. Run it again with publish `pypi`, then `pip install truefill==<version>` in a fresh environment. An index never
   takes the same version twice: a fix after that is a new version.

By hand from a Mac instead (macOS wheels only, so Linux and Windows would build the sdist and need Rust):

```
rm -rf dist
uvx maturin sdist --out dist
uvx maturin build --release --out dist
uvx maturin build --release --target x86_64-apple-darwin --out dist
uvx twine check --strict dist/*
uvx twine upload --repository testpypi dist/*
uvx twine upload dist/*
```

`twine upload` asks for a username, `__token__`, and an API token as the password (Account settings, API tokens). The
first upload needs a token for the whole account; replace it with one scoped to `truefill` right after. Keep it in your
password manager or type it: never in a file of this repository.

## Repository layout

```
crates/core   the maths: series, indicators, rules, the bar engine, datasets, recordings as bytes (no I/O)
crates/py     the compiled core of the Python library
python/       the Python library `truefill`: Bot, Param, every indicator, the worker, the command line
crates/data   venue clients and the store on disk
crates/live   the venues' public WebSockets and order book recordings
crates/fill   true fill and paper market making: orders replayed on a recording through Monte
crates/pool-math  one file of Monte's venue crate, in place of the whole crate
crates/host   everything the window can ask, behind one function
crates/dev    the host over HTTP for development
crates/cli    `truefill test` and `truefill fill`, the command line on the host; the app's own program answers as it too, not on Windows
app/          the window: React + TypeScript (app/src) in a Tauri 2 shell (app/src-tauri)
bots/         the 37 starter bots
golden/       the reference maths the tests compare against
scripts/      packing the sample market, bundling Python, making and signing the disk image,
              every test in one command, every screen in headless Chrome
.github/      the Windows and Linux builds and the Python library's wheels, made on GitHub
docs/         the pictures of this page (img/), the study of how much of a backtest survives the book, true fill against real
              orders, where the coin logos come from
```

## Network and privacy

- The app talks to the four venues' **public** market data endpoints (HTTPS for the list of markets,
  candles, funding and figures such as open interest, WebSocket for the live book; some indicators read another venue's
  figures, so on a Lighter chart they ask Binance or Hyperliquid about the same coin), to OKX's public files for a past day's
  order book and old funding, to Monad's public RPC for Kuru's order book,
  live and past days, and its fees (`https://rpc.monad.xyz`, no key: the market contracts' logs, their `getL2Book`
  view and their fee views), to Kuru's data API for its markets and candles
  (`https://api.mainnet.kuru.io/api/v1/markets`, no key), and to
  Truefill's archive for old Hyperliquid candles (`GET https://api.getchord.xyz/v1/hl/candles`, no key), and to
  GitHub to see whether a newer Truefill is out (below), and, only for a bot you publish, to
  `https://api.getchord.xyz/v1/published` (below). Nothing else.
- About once a day, and when you press Check now in What's new, the app reads this repository's list of releases
  (`https://api.github.com/repos/tuantqse90/truefill/releases`) and, when one is newer, its `CHANGELOG.md`
  (`https://raw.githubusercontent.com/tuantqse90/truefill/main/CHANGELOG.md`). The same bare request as the venues':
  no key, nothing about you or your computer. A newer version is said once in the bell; Download opens the disk image
  (on Windows the installer) in your browser and nothing installs itself. Settings, "Look for a new version once a
  day", turns it off.
- A paper bot's position on Lighter, or its long position on Kuru, can be opened in Chord (`https://getchord.xyz`) in
  your own browser, with the side and the size filled in, on Lighter the leverage too: Truefill writes the link and asks
  the system to open it, sends nothing itself, and places nothing. For Lighter it is the market on Robinhood Chain, with
  a book of its own, and the bot's stop and take are not carried over. For Kuru the stop and the take are links of their
  own. Nothing else is opened but this repository's release pages and, when you send an error report, your mail program
  or GitHub's page for a new issue.
- **Publish** (a paper bot's bar) puts the bot on a page of its own at getchord.xyz, for anyone to read: the name, who
  it is by and the line you wrote, the code of its own file (not files it imports), its market, inputs and paper money,
  its saved test (not one made on Binance), and from then on its paper trades and what it holds. A bot on Kuru or on
  imported candles can not be published, nor one with paper money under $10 or over $10,000. Before anything leaves, the
  app looks through what would be sent for keys, wallet phrases, emails and paths with your name, and refuses if it
  finds one. Continue sends the draft (`POST /v1/published/drafts`) and opens its link; nothing is public until you
  press Publish there, signed in. The app then collects the page's own key (kept in `published.json`, readable by you
  only) and posts that bot's paper trades as they happen, and every 5 minutes that it is there and what it holds. An
  order over $10,000, and a sale made by stopping the bot, do not reach the page. Exchange keys, real trades, other bots
  and where the file is never go. Take it down deletes the page at once. Deleting the paper bot does not: take the page
  down first.
- There is no account and no key is ever asked for. Up to 0.1.4 you could make one, a name with a key in the keychain
  of your Mac. The app no longer reads it: `account.json` in the app's folder and the keychain item
  `xyz.truefill.account` stay until you delete them, and your bots and results stay where they are.
- No telemetry. Bots, tests, data and recordings stay in the app's folder, and "Export everything" hands you your
  bots, tests and journal as one zip, without market data, recordings and imported candles.
- A screen that stops takes only itself down and offers an error report: versions, your computer's chip, memory and free
  disk, counts, the last screens and commands with their times, and the place in Truefill's code, about 30 lines. You
  read all of it, change what you like, and send it from your own mail program or GitHub, or not at all.
  `scripts/report_check.ts` puts made-up names, paths, keys and code everywhere and looks for them in the text.

## Status and limits

- **No live trading.** v1 is the tester and paper. There is no code path that signs or sends an order.
- True fill needs a recording of the seconds a trade happened in: one you recorded, or for OKX a past day read from
  the venue's files, or for Kuru a past day read from the chain. A test over a year is checked only where a recording
  covers it. Trades brought from another tester need no recording: OKX's days are read for them.
- True fill prices each trade by itself. A trade it could not price is left out of the true net, and the trades after
  it are priced as if it had been closed.
- True fill sends every order without a price limit unless you set one. When one side of the book is empty, the order pays
  whatever is left there, and a few such trades can make most of a bot's loss: in one of our own runs, 7 % of the trades made
  95 % of the loss. The check counts the trades filled 5% or more away and shows the answer without them.
- Market making takes the middle of the order book as the price only while its two sides stand within 2% of each other. Wider
  than that, the last price counts, and the quoting rule takes its quotes back until the two sides meet again. On a thin market
  such as MON on Kuru that is a part of most days: the result says how long the rule stood still. A maker bot keeps its quotes;
  its `self.pnl` goes by the last price there too.
- Kuru is a spot market. A short, leverage above 1x, and quotes to sell coins you do not hold can not be made there, though a
  test counts them.
- A venue's list holds the markets that trade today. One that was taken off is not in it, so a test of last year on
  today's markets leaves out those that failed, and can look better than it was.
- True fill has not been compared with a real order of our own, nor paper market making with a real quote of our own.
  Other people's public orders have been: docs/real-orders.md.
- A maker bot sees the venue's book as recorded: its own quotes are not in it, and one book is the only market it
  hears. It has no parameters of its own on the Market making screen (they are its code's). Kuru's fee is a new
  account's: a tier of your own is a fee you set.
- The app is for the Mac only. A Windows app is built on GitHub, unsigned, but nobody has tried it on a Windows machine
  yet, so there is none to download. There is no Linux app to download. The macOS build is not signed with a Developer ID nor
  notarised yet (`make_dmg.sh` is ready for both).
- The Python library is not on PyPI, and a package of that name there is not ours: do not install it, build it from this
  repository (Build and run).
- Nothing syncs between machines. To move, copy the app's whole folder. "Export everything" is your own work only: a book you
  recorded on Lighter, Hyperliquid or Binance and candles you imported are not in it, and nobody can download them again.
- Alerts are lines in the app's bell; no system notification is sent.

## Licence

Apache 2.0, the whole repository: see [`LICENSE`](LICENSE).

Monte is Apache 2.0 as well, copyright its authors. Truefill uses it as a library, its files unmodified; of its venue
crate only one file is taken (`crates/pool-math`). The app carries both licence texts and a NOTICE in
`Truefill.app/Contents/Resources/licenses/` (source: `app/src-tauri/resources/licenses/`). The Python library's compiled
core holds the quoter a maker bot quotes through, so its wheel carries the same files.

The logos in `app/public/coins/` belong to their owners. They are there only to name a market. Their sources: [`docs/coin-logos.md`](docs/coin-logos.md).
