// Every public message of some Hyperliquid coins as it arrived, one JSON a line. A second recorder beside Truefill's
// own, with none of its code: scripts/second_hl.py works the orders out again from this file. Node 22 or newer.
//   node scripts/listen_hl.mjs raw.jsonl 75 AAVE XRP LINK        (75 minutes)
import { createWriteStream } from "node:fs";

const [out, minutes, ...coins] = process.argv.slice(2);
if (!out || !(minutes > 0) || !coins.length) { console.error("listen_hl.mjs <file> <minutes> <COIN>..."); process.exit(2); }
const file = createWriteStream(out, { flags: "a" });
const end = Date.now() + minutes * 60_000;
let ws, last = Date.now(), n = 0;

function open() {
  ws = new WebSocket("wss://api.hyperliquid.xyz/ws");
  ws.onopen = () => {
    for (const coin of coins) for (const subscription of [{ type: "l2Book", coin }, { type: "l2Book", coin, fast: true }, { type: "trades", coin }]) ws.send(JSON.stringify({ method: "subscribe", subscription }));
  };
  ws.onmessage = (m) => { last = Date.now(); n++; file.write(`{"at":${last},"m":${m.data}}\n`); };
  // the gap stays visible: a line without a message
  ws.onclose = () => { file.write(`{"at":${Date.now()},"closed":true}\n`); if (Date.now() < end) setTimeout(open, 500); };
  ws.onerror = () => {};
}

open();
setInterval(() => {
  if (Date.now() > end) { ws.close(); file.end(() => { console.log(`${n} messages`); process.exit(0); }); return; }
  if (Date.now() - last > 15_000) { last = Date.now(); ws.close(); } else if (ws.readyState === 1) ws.send('{"method":"ping"}');
}, 10_000);
