# Paper market making on Hyperliquid, 0.1.4 against 0.1.5

Up to 0.1.4, paper market making on Hyperliquid had two mistakes, both put right in 0.1.5:

- A market where nothing changed for five seconds was taken for a lost connection, and every quote was dropped: 75 times in
  69 minutes on four markets, where the line was never lost.
- A trade that arrived just after the book that already showed it was taken from the queue twice.

Over the same 69 minutes, a bid and an ask of $100 at 1 bp from the mid:

| Market | Moved every | Result in 0.1.4 | Result in 0.1.5 |
|---|---|---|---|
| AAVE | 1 s | -$5.80 | -$6.49 |
| XRP | 1 s | -$9.87 | -$11.41 |
| DOGE | 1 s | -$9.90 | -$11.15 |
| LINK | 1 s | -$5.36 | -$5.16 |
| AAVE | 30 s | -$3.80 | -$3.20 |
| XRP | 30 s | -$6.53 | -$4.91 |
| DOGE | 30 s | -$10.26 | -$7.91 |
| LINK | 30 s | -$4.57 | -$4.10 |

Across 24 such tests the result moved by 16 % at the median and 60 % at most, up in some and down in others. Recordings
of Hyperliquid made before 0.1.5 keep the first mistake: they can not tell a quiet market from a lost line, so record those
markets again, then test again.
