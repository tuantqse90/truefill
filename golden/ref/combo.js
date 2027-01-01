// ---- combinations: rule wording, ways a rule can read an indicator, and the ready-made sets ----
const CB = (() => {
  IX.BY.fyr.mid = 0; const G = new Set(['adx', 'adxw', 'chop', 'vhf', 'natr', 'bbw', 'hv', 'atr']), LV = { adx: 25, adxw: 25, chop: 50, natr: 1.2, bbw: 4, hv: 60, rsi: 50, mfi: 50, stoch: 50, cci: 0, fyr: -5, bbp: 0.05, cmf: 0.1, wpr: -50, volu: 1.5 }, DIP = { rsi: 40, mfi: 30, stoch: 20, cci: -100, wpr: -80, bbp: 0.05, fyr: -5, dem: 0.3, srsi: 20 };
  const ways = (x) => x.id === 'volu' ? ['busy'] : G.has(x.id) ? ['gate', 'cap'] : x.own && x.mid !== undefined ? ['side', 'over', 'dip'] : x.own && x.rg && x.lv ? ['side', 'over', 'dip'] : ['side'];
  const NAME = { side: 'Its direction', over: 'Above', dip: 'Below', gate: 'At least', cap: 'At most', busy: 'Busier than usual' }, ROLE = { side: 'Direction', over: 'Direction', dip: 'Timing', gate: 'Filter', cap: 'Filter', busy: 'Filter' };
  const level = (id, w) => w === 'dip' ? DIP[id] ?? LV[id] : w === 'cap' && id === 'adx' ? 20 : LV[id];
  const mk = (id, way, lv, p) => { const x = IX.BY[id]; way = way || ways(x)[0]; return { id, x, way, lv: lv ?? level(id, way) ?? x.mid ?? 0, p: IX.defs(x, p), on: 1 }; };
  const num = (v) => String(+(+v).toPrecision(4));
  const say = (r) => { const n = IX.label(r.x, r.p); return r.way === 'side' ? n : r.way === 'busy' ? `Volume ${num(r.lv)}x usual` : `${n} ${{ over: 'above', dip: 'below', gate: 'at least', cap: 'at most' }[r.way]} ${num(r.lv)}${r.x.u || ''}`; };
  const py = (r) => { const c = IX.code(r.x, r.p); return r.way === 'side' ? `direction(${c})` : r.way === 'busy' ? `busy(${num(r.lv)})` : `${{ over: 'above', dip: 'below', gate: 'at_least', cap: 'at_most' }[r.way]}(${c}, ${num(r.lv)})`; };
  const read = (d, r) => { const v = RB.read(d, { id: r.id, p: r.p, way: r.way, lv: r.lv }); v.gate = r.way === 'gate' || r.way === 'cap' || r.way === 'busy'; return v; };
  const join = (V, n, mode) => { const p = V.filter((v) => !v.gate).length; return p ? RB.most(V, n, mode === 'Most' ? Math.floor(p / 2) + 1 : p) : new Int8Array(n); };
  const S = [
    ['Trend with money behind it', [['cross'], ['obv']], 'Two averages pick the side. On balance volume has to agree.'],
    ['Donchian and heavy volume', [['donch'], ['volu', 'busy', 1.5]], 'Price is in the upper or lower half of its range while volume is 1.5 times normal.'],
    ['Trailing stop in a trend', [['chand'], ['cross']], 'The stop and the slow trend point the same way.'],
    ['Two kinds of momentum', [['tsi'], ['cross']], 'A quick measure and a slow one say the same.'],
    ['Stretched twice', [['bbp', 'dip', 0.05], ['rsi', 'dip', 30]], 'At the edge of the Bollinger band and RSI is stretched too. Buys the fall, sells the rise.'],
    ['Supertrend, confirmed', [['super'], ['rsi', 'over', 50], ['volu', 'busy', 1.5]], 'Trend, momentum and volume together.'],
    ['Buy the dip in a trend', [['cross'], ['rsi', 'dip', 40]], 'The trend is up and RSI has cooled off, or the other way round.'],
    ['Bill Williams pair', [['alli'], ['ao']], 'Alligator is open and Awesome agrees.'],
    ['Triple screen', [['macd'], ['stoch', 'dip', 20], ['ema', 'side', 0, { n: 200 }]], 'Long trend, then momentum, then a dip.'],
    ['Trend, only when strong', [['cross'], ['adx', 'gate', 25]], 'The filter every course teaches.'],
    ['Cloud and strength', [['ichi'], ['adx', 'gate', 25]], 'Ichimoku picks the side, ADX has to be high.'],
    ['MACD and RSI', [['macd'], ['rsi', 'over', 50]], 'The first pair most people try.']
  ].map(([name, r, w]) => ({ name, w, rules: r.map((q) => mk(...q)) }));
  return { ways, NAME, ROLE, mk, say, py, read, join, S, level, num };
})();
