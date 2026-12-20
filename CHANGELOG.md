# Changelog

What changed in Truefill, newest first. The download page (getchord.xyz/truefill) shows this file as it stands on GitHub,
so a new entry goes here, in the same shape: `## <version> · <day> <month> <year>`, one line that says what the version
is, then one bullet per change.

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
