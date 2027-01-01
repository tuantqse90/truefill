# Changelog

What changed in Truefill, newest first. The download page (getchord.xyz/truefill) shows this file as it stands on GitHub,
so a new entry goes here, in the same shape: `## <version> · <day> <month> <year>`, one line that says what the version
is, then one bullet per change.

## 0.1.8 · 1 Jan 2027

Unseen days, stock dividends, hidden orders, and results put right.

- **Some figures are lower than before, because the last days no longer count while you choose: 100 of them unless you set another number, and at most half of the range.** They are your unseen days: the check that a bot was not only fitted to the past. The figure beside the code, New bot, all of Combine and the Report's sliders leave them out now, and say so. Compare measures by the days before them and shows them in a row of their own. The Report of the finished bot shows them as before, and saved tests keep their figures. On the sample, MaCross shows +$3,846.54 in 88 trades beside the code, and still +$5,066.73 in 118 on the whole range in the Report. Where a figure does hold those days, it says so: on the chart, in All bots, at true fill, in the bell and in `--json` (`unseen_note`). The "Last 100 days" view is gone from Ready made and Pairs in Combine: the one you pick has a line with its unseen days.
- **A stock's dividend is now paid in a test on Binance.** A stock market there pays it as a second funding payment right beside the regular one, and Truefill kept only the first. A long of $10,000 in KOUSDT held from 1 to 30 December 2026 showed +$1.77 of funding, and +$56.93 is right; a short showed -$1.77, and -$56.93 is right. It changes tests that held a stock or a fund over such a day, the first in May 2026: SPY, QQQ, AAPL, MSFT, NVDA and KO among them. On two funds one payment was more than a tenth of the position. Coins have no such payment. Truefill asks once more for the days already on your computer soon after it starts, and the bell names each market that changed: run its tests again, a saved one keeps its old figure. A paper bot that held one over such a day shows its right profit from the next candle on. Without a network it tries again later. Dividends on other venues are not counted yet.
- **Some results were wrong until now. When one of the next lines is about a bot of yours, test it again: a saved test keeps its old figure.**
- A bot that computes something in `__init__` saw every bar of the test there, the later ones too, so its result could be too good. Now it sees no later bar.
- A bot that kept `bar` on self, as in `self.entry_bar = bar`, read the newest bar there instead of the one it kept, so it could close late or never.
- Optimise, for a bot with a list, dict or set in its class or its file: what was in it was carried from one combination to the next, so every combination after the first could be wrong. Run such a search again, in the Python library too.
- A bot made in Combine with a volume rule whose average you had moved used 20 bars all the same. Make it again there, or write your number into its code: `busy(1.5, bars=50)`.
- Kuru raised its fees on 22 December 2026: a taking order now pays 0.045% a side, before 0.02%. New tests use that; a fee you set yourself stays. A paper bot already running keeps the fee it began with.
- Funding stayed 0 for candles whose download you stopped or whose network was lost, so a position held over them was free. The next download or update of that market brings it: test on it again after that.
- A candle saved before it closed counted as a closed one later. It was the last candle of a test, until the next update. Now a test leaves it out until an update has brought it whole.
- **Market making tests on recordings of Lighter give other figures than in 0.1.7.** Lighter lists the trades of one moment newest first, and a liquidation twice, and Truefill read them that way: when a large order went through a price, a quote there was filled by coins that others ahead of it had taken, so it filled too often. The trades are now read in the order they happened. Recordings you have are turned around as they are read, but a liquidation stays in them twice. Resting orders under true fill use the same rule. Run such tests again.
- **Binance's contracts on stocks, metals and currencies cost less than Truefill took.** A regular account pays 0.04% on a taking order there and nothing on a resting one; until now it was 0.05% and 0.02%, as on coins. Tests, true fill, Paper and Market making take the right fee now, unless you set your own in Settings. Paper bots that run keep the fee they started with.
- **The line to Lighter no longer drops every two minutes.** Lighter closes a line it hears nothing on, and Truefill said nothing. Every recording and live quote bot there missed about a second each time, and the test did not say so.
- **A stock split or a rebase in the candles is named on the Report.** A test counts it as a price move, so its result is wrong; until now nothing said so. Test the days before or after it. Tests saved before do not have the line: run them again to see it.
- A bot that closes with its own word "Stop", "Take" or "End" was priced at true fill as if the venue had closed it. Run its test again, then its true fill check: a saved test still has the old words. Its trades say "Own stop", "Own take" and "Own end" now.
- "Keeps half at true fill" on the Report counted also for a check on another deposit, leverage, fee or funding. Now it counts for the same ones only: check such a test again.
- Compare called the test with more dollars the better one also when the two had another deposit, leverage or fee, or ran over other days. It now shows what differs and names none.
- Paper compared a bot with a test of another deposit, leverage or fee. It now says so instead.
- A paper bot on Binance could decide on a candle whose last trades were still missing. It now waits 10 seconds for them.
- Bring trades: a file whose fees are written with a minus was paid its fees at the real fill. Bring it again.
- Bring trades: a file whose profit is before its fees was compared with a real fill after them, so it kept too little. The fees are now taken off both, and the screen says so.
- Bring trades: a TradingView list whose account has another currency than its prices gave a wrong kept percentage. Both figures are now by its prices, before fees.
- Bring trades: a file whose sizes are dollars or contracts was read as if they were coins. When its profits do not fit its sizes, it now shows no kept percentage and says why. The same when a file has profits after fees and no column for the fees.
- A recording that could not start with the app, or that met a full disk, stayed off while the screens said Recording. It is now tried again every minute. Until it runs, the screens say "Not recording" with the reason, and the bell says it once.
- **Trades with hidden orders no longer move your place in the queue.** On some venues part of the trades fill orders that the public order book never shows. Truefill took them for trades against the orders ahead of yours, so a resting order could fill too early; on one venue it left them out, also of the trade list and the volume. Now they are there, and such a trade fills your order only when your price was better. A recording made before this version does not know which trades these were: under Past days, pick a day you have and download it again, or record anew. What you recorded yourself stays, and where such a recording began before that day and runs into it, it is still the one used.
- An older Truefill can not read the parts of a new recording that hold such a trade, and leaves them out without a word: do not go back to one with new recordings. From this version on, a recording that can not be read says so where its figures would stand.
- Market making says how many of its fills came from the other side of the order book moving to the quote, not from a trade. A real quote may not fill then.
- **Tests of the built-in quoting rule on a thin market such as MON on Kuru give another result than in 0.1.7.** While the two sides of the order book stand more than 2% apart, or one is empty, the rule now takes its quotes back and waits. Before, it went on quoting around the middle of that book, far from any trade. Its losses there are smaller, and most of that comes from standing still, not from better fills. A result says how long the rule stood still, when it did.
- In such a book, what is held is now valued at the last price, not at the middle of the book. A maker bot of your own keeps its quotes, and only its profit changes, unless it decides by `self.pnl`: that is the new figure too.
- A saved test keeps its figures. One on Kuru, and one that ended in such a book, says which version made it.
- Once you have looked at the unseen days they are no longer unseen. For a fresh check, get newer candles. Optimise opens on the search alone; switch to Unseen to see those days, and from then on, until you close Truefill, every setting you pick in that search says so. The list of tests to compare has no unseen column any more.
- **The Mac app is now the command `truefill` too.** `truefill test my_bot.py --data candles.csv` tests a bot on your own candles, without the window and without building anything. With `--fill --market SOL`, or `truefill fill trades.csv --market SOL`, it prices the trades on a real order book: it first says how much it would download, and `--yes` reads it. Homebrew puts the command on your path; with the disk image, make a link once (README).
- On a computer with several users, only you can look into the folder a command's run works in.
- **True fill shows where a bot can be checked today.** When its venue gives no past order books and you have recorded none, the screen names the venues that do and takes the bot there. The first start says it too.
- Past days says how many trades of the bot's last test opened on each day, and how many more can be checked with the days you pick.
- Lists of trades say Long and Short, not Buy and Sell. The exported file keeps Buy and Sell. The Report's months have a % sign, and the bar over a bot, its Report, Compare and the bell name its file, so two copies can be told apart.
- A bot that stops only in the unseen days no longer loses the whole Optimise run: the search is kept, and those days say why they have no figure. In the Python library `truefill.test` and `truefill.optimise` keep days back with the new `unseen_days=100`; without it they use every day, as before.
- At the first start, the markets you picked are kept when their download stops or fails, and a market that is already on your computer shows its whole name.
- A venue that does not serve your region says so. Before, it looked like one that was not asked yet.
- New bot says that it is testing the ready bots while it does.
- Hyperliquid's market list shows the mark price. Before, it was the middle of the book.
- Code: closing it with a change nobody kept no longer loses the version before.
- What you wrote into an error report is still there when you close the report and open it again.
- Building the library or the command from the source needs Rust 1.95 now.
- The order book simulator under true fill is its newest release, of 31 December 2026.
- The licence notice in the app named an older version of that simulator in 0.1.5, 0.1.6 and 0.1.7. It is right again.

## 0.1.7 · 24 Dec 2026

True fill from the command line.

- **`truefill test my_bot.py --data candles.csv --fill`** runs the test and prices its trades on a real order book, as Bring trades does in the app. **`truefill fill trades.csv`** does it for the list of another tester. Both first say how many trades can be checked and how much has to be downloaded, and read nothing until you add `--yes`. For now the command is built from the source (README).
- On the command line your bot's candles are compared with the venue's own on every day that would be priced. When one of those days differs, it is named and there is no figure: the file is another venue's, or its times are not UTC all year.
- Bring trades now says under the result when a list is a report of Truefill's own: such a report is not compared with a venue's prices.
- The Chart's large price is the last price when one side of the order book is all but empty, and when there is no such price it says so. Before, it was the middle of that book, far from any trade: MON on Kuru once read 0.0145 while it traded at 0.0087.
- With one side of the book empty, Depth shows the other side and the trades. Before, it said that it was still connecting.
- Monte, the order book simulator under true fill, moves to 0.4.0 without moving one fill.

## 0.1.6 · 24 Dec 2026

The trades of another tester on a real order book, and a price limit at true fill.

- **Bring trades.** Drop the list of trades of a test you ran in TradingView, backtesting.py, Freqtrade or vectorbt, or a CSV of your own, and see what is left of it on OKX's order book. The bot is not needed, and nothing in the file is run. Truefill first finds out whose prices your test used, to the last digit, and says so when it can not.
- A brought trade that can not be priced says why and is in no sum: no order book for that moment, an entry inside its bar, an exit whose moment nobody knows. The reason of an exit is read in the words of MetaTrader, cTrader, Freqtrade, vectorbt and NinjaTrader; a word Truefill does not know is named, not guessed.
- Over a brought list, trust the total more than any one trade: a stop gets the worse of the two books around it, a few still come out too good and others too harsh, and over many trades this mostly evens out.
- **Two tests, trade by trade.** Lay a list of another tester beside a test of Truefill: how many trades are the same, and the first bar where the two differ. It says when the file is on another clock.
- **A price limit at true fill**, off unless you set it: 1, 2 or 5%. An entry the book can not fill inside it is not made. A close is sent again until it is filled, and the bot opens nothing before that. A saved check and the Report say which limit it was made with, and the Report does not count a check in which fewer than half of the trades got a price.
- **Trades filled far from the test's price are counted.** When a fill was 5% or more away, mostly because the order book was all but empty there, the check says how many trades that is and shows the result without them beside the whole result.
- **A size written as `Param("50%")` buys half of the balance.** Before, it bought for $0.50: run such a bot again.
- A take that did not fill before its bar was over has no price, and the check says why. Before, one that filled in the first moments of the next bar was counted, so a true fill check with takes can give another result than in 0.1.5.
- Eleven indicators have figures again, on every market whose coin trades on Binance or Hyperliquid: open interest, long accounts, top traders, taker volume, premium and the gaps between venues. Your computer fetches them after a download. Binance keeps open interest and the accounts for the last 30 days. Where there are none, the app says why.
- A test says how many orders did nothing because the bot already held that side, and why a test has no trade. A stop on the class that was never used, a signal that was never asked and a misspelt line are named.
- When a bot stops on the unseen days alone, the Report says so. Before, it said that no days were kept unseen.
- The Report says how many trades reached their stop and their take in the same bar, and what the take first would have made.
- The exported report holds every trade's size, fee and profit in full. Before, a size was cut to four decimals.
- Import CSV says how many lines had the time of another line, and whether their prices differed: often that is two markets in one file.
- Opening a .py file and pasting code ask first, because reading a bot runs it. A bot runs like any program on your computer: read one that somebody else wrote.
- A screen that stops offers an error report. You read all of it and send it yourself, or not.
- `truefill test my_bot.py --data candles.csv` runs a test from the command line, for now built from the source (README). Exit code 0 is a result, 1 is none, 2 is a wrong file or option.
- A bot tested on Binance is published without its test: its page shows the code, the settings and the paper trades, and the Publish sheet says that the test stays on your computer.
- Also: "Use in a rule" is shown only for an indicator that can be one; from Python and the command line, a bot saved twice in the same second is no longer tested with its old lines; and Monte, the order book simulator under true fill, moves to a2b1c57c without moving one fill.

## 0.1.5 · 23 Dec 2026

True fill prices stops and turns as a real book would, and paper market making reads Hyperliquid right.

- A stop in true fill now goes off at the first trade at its level. Before, it went off as soon as the best price in the book got there, and its fill was too good: on Kuru, 8 to 14 December 2026, by 26 bps a stop on MON, 11 on cbBTC and 7 on WETH, at $1,000.
- When a bot turns from long to short or back, its two orders now use the order book one after the other, the close first and the new position on what is left; before, each was priced as if it were alone, which was too good: on Kuru, 8 to 14 December 2026, by 4.3 bps on MON and 2.5 on WETH at $1,000 (the median), while at $100 most turns cost the same as before. If the book cannot fill the close, the new position is not opened, and the check says so.
- So a check with stops or turns can give another result than in 0.1.4: of 64 checks at $1,000 (32 starter bots on MON and on WETH), counted on the trades both versions could price, 42 came out worse, 10 better and 12 the same. Better ones are possible because the old rule sometimes set a stop off at a quote where nobody had traded yet, and a check can also look better because a losing trade could no longer be filled and is left out.
- A check made before 0.1.5 that holds a stop, a turn or a liquidation says it is out of date and runs again in one click. So does a true fill check or a quoting test that 0.1.3 or older made on Kuru, and the Report no longer counts it.
- True fill sends every order without a price limit, so when one side of the book is empty the order pays whatever is left there, and a few such trades can make most of a bot's loss: in one of our own runs, 7 % of the trades made 95 % of the loss. Look at the largest losses before you judge a bot.
- **Paper market making on Hyperliquid was wrong in every version up to 0.1.4: record those markets again, then test again.** A market quiet for five seconds was taken for a lost connection and every quote was dropped, and a trade that arrived just after the book that already showed it was taken from the queue twice; across 24 tests the result moved by 16 % at the median and 60 % at most, up in some and down in others (docs/hyperliquid-quoting-0.1.5.md).
- Recordings of Hyperliquid made before 0.1.5 can not tell a quiet market from a lost line, and the screen says so beside the holes; the page of a bot started before 0.1.5 says its result is counted both ways. True fill of single orders on Hyperliquid moved for 42 of 27,462, by 1.2 bps at most.
- The place in the queue is called what it is, an estimate: a public book shows how much waits at a price, not who leaves. Checked against orders that really happened, 301 of 302 resting orders at the best price on Hyperliquid filled or did not fill as they did at the venue (docs/real-orders.md).
- The account is gone. Your files, with the folder and the export, are one click from Settings; bots and results of somebody who had an account stay as they are.
- A screen that stops working no longer empties the window: it says so, the top bar stays, and "Open it again" opens it again.
- Eleven indicators that read figures of Binance or of a second venue (open interest, long and short accounts, taker volume, premium, funding and price gaps) have none for now: their numbers are no longer packed with the sample market.
- The study of how much of a backtest survives the book is back in the README, measured again on Kuru's WETH, cbBTC
  and MON with long trades only and a 1% price limit on every order (the study's: the screens set none), with the
  code to run it yourself.
- The README says how to get the Python library (it is not on PyPI, and a package of that name there is not ours) and how your own candles go in from Python, and that a venue's list holds only the markets that trade today, so a test of last year on today's markets can look better than it was.
- Also: a bot written for another tester says what is wrong when it is opened; Supertrend and Chandelier point nowhere until they have their bars; `sessions`, `fair_value_gaps`, `candle_patterns` and `round_numbers` are drawings only, and the guide says so; Keltner, Stochastic RSI and True strength say which of their lengths is fixed; the bot guide says what happens to a position still open on the last candle, how the Sharpe ratio is counted and how `opening_range` counts its hours; Optimise opens on the best set of the search; and Monte, the order book simulator under true fill, moves to 5ff48502 without moving one fill.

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
