# Changelog

What changed in Truefill, newest first. The download page (getchord.xyz/truefill) shows this file as it stands on GitHub,
so a new entry goes here, in the same shape: `## <version> · <day> <month> <year>`, one line that says what the version
is, then one bullet per change.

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
