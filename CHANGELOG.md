# Changelog

What changed in Truefill, newest first. The download page (getchord.xyz/truefill) shows this file as it stands on GitHub,
so a new entry goes here, in the same shape: `## <version> · <day> <month> <year>`, one line that says what the version
is, then one bullet per change.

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
