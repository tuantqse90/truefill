# Changelog

What changed in Truefill, newest first. The download page (getchord.xyz/truefill) shows this file as it stands on GitHub,
so a new entry goes here, in the same shape: `## <version> · <day> <month> <year>`, one line that says what the version
is, then one bullet per change.

## 0.1.4 · 22 Dec 2026

Figures that are right on every timeframe, and a paper bot can have a page of its own at getchord.xyz.

- If you have tests saved before this version: their Sharpe ratio reads differently on every timeframe but 1h, and on 1h where candles are missing. That is a correction, not the market: the old figure was wrong, and the report shows it next to the new one. Run again, a test can also differ in its trades if the bot uses one of the five indicators named below, and in its result if it used leverage or lost money on its first candle.
- True fill on Kuru read the order book just after the next change, so orders at the start of a bar were priced a little wrong: about 6 bps on MON, under 1 on WETH and cbBTC. Your saved Kuru days are put right by themselves, nothing is downloaded again. Run your Kuru tests again: results saved before 0.1.4 keep the old figure.
- Sharpe was right only on 1h candles; on other timeframes it could be several times too high or too low. It counted 24 bars as a day, which is a day on 1h only: Parabolic SAR on SOL's daily candles read 10.68 and is 1.69, on 4h candles 1.79 and is 0.93. A test you saved shows the right figure and says what stood there.
- `hist_vol`, `parkinson`, `garman_klass` and `yang_zhang` are yearly on every timeframe. They were right on 1h only: SOL at 74% a year read 362% on daily candles. A bot that compares one with a number trades another way now off 1h, and its next test says so. Check that number.
- `fisher` works on coins that cost less than a cent. It was stuck at the bottom there.
- A bot on paper is worked out again from its start, so one that reads any of these five can show other past trades after the update.
- A market with missing candles right after its first one keeps its timeframe. 1h candles could be read as 6h, and `funding_paid`, `funding_yearly`, `funding_gap`, `oi_change`, `oi_price`, `taker_ratio`, `premium` and `opening_range` counted too few bars.
- An account never ends below zero. With leverage, a bot that closed at an open far beyond that point could lose $15,000 of $10,000. The report now says the balance was lost, also when funding takes the last of it. An order whose two fees the balance can not pay is not opened.
- Worst drop counts from the deposit. A loss on the very first bar was not in it.
- Combine, Pairs: "Best with" picks partners on the searched days alone. It had looked at the unseen days too, so they looked better there than an honest pick does.
- Combine tests at the leverage you set in Settings, as the bot you make from it does.
- Optimise says that "Best on both" was picked with the unseen days, so for that setting they are no longer unseen.
- The tester's figures are now worked out twice before a release, by a second engine written on its own.
- Publish stands in the bar of a paper bot. Its page shows the bot's code, its market and inputs, its saved test, and its paper trades from then on.
- Before anything leaves your Mac, Truefill looks through what it would send for keys, wallet phrases, emails and paths with your name in them, and stops if it finds one.
- Continue on getchord.xyz opens the page as a draft. Nothing is public until you press Publish there, signed in. Take it down removes the page at once.
- A bot that can not be published says why: Kuru is not there yet, an imported market has no price outside your Mac, and paper money must be $10 to $10,000.

## 0.1.3 · 20 Dec 2026

Small fixes found while filming 0.1.2: dates, sizes and counts that read right.

- "Prices to" at the foot of the window follows the candles the Chart, a test, a paper bot or an alert adds. It kept a folder's old date while the prices were live.
- Past days says what a day takes on your Mac within about a fifth. A quiet day on OKX said 3.2 MB and took 7.9.
- A bot with no numbers to tune goes from the bots list and Replay to True fill, not to Optimise.
- Export everything takes the "Tell me when" alerts too.
- True fill writes its trade counts with the comma: 7,751 of the test's 7,754 trades.
- Code's list of trades heads its last column Why. "Reason" was cut to "Rea…" in a narrow window.
- With too few bars to keep any unseen, the Report says "Keep unseen: none, too few bars", not "Keep 100 days unseen".
- Candles of a CSV that open after now are left out when you import it, and counted with the lines it skipped. "Prices to" showed an hour that had not come.
- A download that stops on a full disk says the disk is full, not "os error 28".
- Market Watch says it is asking while a slow venue answers. It was empty. A past day of Kuru no longer reads "~0 B" before its size is counted.

## 0.1.2 · 20 Dec 2026

Alerts that ring, candles that stay, and a paper bot from the bar of every bot.

Quit Truefill 0.1.1 before you open this version.

- Every alert can ring. Supertrend's never did, nor Donchian's going up, and Chandelier missed its turns. "Tell me when" is kept when you press Save, and Settings turns it off.
- Kuru's candles stay on your Mac. 0.1.1 dropped them at the second start of a new install.
- A saved test never changes. It keeps the code it ran with, and the helper files the bot imports. So does a bot on paper.
- Run on paper stands in the bar of every bot. It needs no recorded order book.
- One Truefill at a time. A second copy says which version has your data, runs no bot, and starts once the other one is closed.
- Pause, Close position and Stop count from the moment you press them, also right after opening, while a paper bot still takes in the candles it missed.
- A long test shows how far it is, has a Stop, and may take half an hour. It ended after 30 seconds before.
- The Sharpe ratio counts the last part of a day. The same trades could read 1.38 or 1.49 by the hour a test ended. The Sharpe of a new test can differ a little from a saved one; net, trades and worst drop do not.
- Kuru's taker fee is 0.02%, read from the chain. 0.1.1 counted 0.095%, so its tests on Kuru look worse than they are. Test those bots again.
- Combine, Ready made and Pairs end at the last closed candle, as the bot you make from them does, and their account is after the closing fee.
- Market making takes a bot in Python: where it quotes, how much, and when it stands aside. Docs has two whole ones.
- A paper bot's position on Lighter opens in Chord, filled in, for you to place yourself.
- A token's logo beside its name, on every screen.
- The Report says when an order was larger than the balance, and when the whole balance was lost.
- A damaged candle file is put aside and the bell says how many candles it lost. A full disk is called that.
- A bot or a helper file may have any name, also one Python uses itself, such as `token.py` or `signal.py`. In 0.1.1 a bot saved as `token.py` stopped every bot.
- In the smallest window everything can be read and pressed. The Report draws its curve there, and nothing on Report, True fill, Indicators, Combine and Chart is cut off.

## 0.1.1 · 18 Dec 2026

Paper market making, and the app now tells you when a newer version is out.

- Market making on paper: one quoting rule (spread, size, refresh, skew, one side or both) tested on a recorded order book, or quoting on the live book, filled by the same simulator as true fill. Paper, then Market making.
- Truefill looks on GitHub once a day for a newer version and says so in the bell, with the download for your Mac. Settings turns it off. Nothing installs itself.
- What's new: opens once after an update, and from Settings and search.
- Builds for both Apple silicon and Intel Macs.

## 0.1.0 · 17 Dec 2026

The first build to download: `Truefill_0.1.0_aarch64.dmg` for Apple silicon and, from 18 Dec, `Truefill_0.1.0_x64.dmg` for Intel. macOS 12 or later, Python inside.

- Kuru on Monad is the fifth venue: its own candles for all ten markets, its order book recorded live from the chain, and true fill on that book.
- A paper bot's long position on Kuru opens in Chord, filled in, for you to place yourself.
- The app carries its licence, Monte's licence and a NOTICE, in `Truefill.app/Contents/Resources/licenses`.
- Monte, the order book simulator under true fill, moves to 9ce2dc52; every true fill answer is unchanged.

## 0.1 · 12 Dec 2026

The code made public under Apache 2.0, with an eight minute tour of every screen.

- Chart, Indicators, Combine, Bots, Report, Replay, Optimise, Compare, True fill, Paper, Data and Docs.
- Four venues: Lighter, Hyperliquid, Binance and OKX. Hyperliquid candles go back as far as Chord has kept them.
- True fill on books recorded live, and on past days from OKX's own order book files.
- 140 indicators, each with its direction rule, and none shows a bot the future. 37 starter strategies in New bot.
- The editor suggests the whole library. Docs has Copy for AI: the library on one page, for your assistant.
- Leverage and funding in a test, stop and take in Replay, a date range when adding data.
- Pause a paper bot or close its position by hand, alerts in the bell, your own indicator on the chart, Export.
- Import CSV: candles from a file of your own become a market.
