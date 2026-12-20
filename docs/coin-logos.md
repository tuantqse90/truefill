# Coin logos in Truefill

437 files, `app/public/coins/<NAME>.webp`, 96 px, opaque, about 0.7 MB together. They are in the app, so a logo shows without a connection. The
list the app reads is `app/src/ui/coins.ts`; `scripts/screens.ts` stops when the list and the folder differ. The logos belong
to their owners and only name a market.

Taken 19 Dec 2026. On that day they cover 98.5% of the 24 hour volume of the five venues (1,098 of 1,736 markets) and 97 of the
100 largest coins. The three without one (SOXS, SNXX, SQQQ) are leveraged funds with no mark of their own; they show a letter.
ARM, QCOM, COHR and APP on Binance were added on 20 Dec 2026: Binance lists each as a share, and the price of the share token the picture
comes from was within 0.6% of it. Next to add: PI on OKX, whose mark none of the routes below has.

## Where each comes from

The pictures getchord.xyz shows, so a coin looks the same in both places, in this order:

1. **Chord's logo of a market**, `GET /v1/logo/perp/<SYMBOL>` (Lighter's own icon for its market, else Hyperliquid's).
2. **Chord's logo of a token**, `GET /v1/logo/<chain>/<address>` or `/v1/logo/solana/<mint>`, by the contract of the asset the venue lists.
3. A token list, by the same contract: PancakeSwap's extended list, CoinGecko's list per chain, and Trust Wallet's assets (MIT) for
   the own coin of a chain Chord does not serve.

## A ticker is not an asset

Route 1 matches letters only, so each logo was held against the asset the venue trades: CoinGecko's id for that venue's
ticker (`/derivatives/exchanges/<venue>?include_tickers=unexpired`) and the price on each venue. Then every picture was looked at.
What that found, and what must be looked at again when a logo is added:

- Same letters, another asset on one venue (the letter is shown there, `ANOTHER` in `coins.ts`): BB on Binance is BounceBit, PRL on
  Binance is Perle, QNT on OKX is Quantinuum, ON on OKX is ON Semiconductor, PURR on OKX is a share, AI on OKX is Gensyn.
- Wrong picture from route 1: CVX was Chevron's (Convex by its contract now), XAUT carried a wrapped token's badge (the token's own
  now), SOXS was a piece of a "DINARI" word mark, GME a cat, HYUNDAI another Hyundai company, SNXX the mark of SanDisk. The last four have no logo here.
- An old brand: A (Vaulta) still had the mark of EOS. No logo. XLE had a picture nobody could place. No logo.
- One asset, two names: `SAME` in `coins.ts`.

## To add one

Find the asset by its contract or the venue's own page, take the picture from the routes above, make it a 96 px opaque WebP with the
mark inside the circle (a mark on no background goes on white, a light mark on `#15171C`), add the name to `coins.ts` and a line here.

## By contract (route 2)

The mark on three of the share tokens sits in a pale ring (`cdn.ondo.finance`); only the mark is used: APP `56/0xedb3124e96c64c177eb709cbc64f9977db40ea74`,
ARM `56/0x527c6436e1eaa4f2065cde4090f798cb5d031dd6`, COHR `56/0x0585756aafb241b0f8a9df62db26c566091bde0b`. QCOM is the whole picture of
`4663/0x0f17206447090e464c277571124dd2688e48aea9`.

ACT `solana/GJAFwWjJ3vnTsrQVabjBVK2TYB1YtRCQXRDfDgUnpump`, AGT `56/0x5dbde81fce337ff4bcaaee4ca3466c00aecae274`, AIN
`56/0x9558a9254890b2a8b057a789f413631b9084f4a3`, AIOT `56/0x55ad16bd573b3365f43a9daeb0cc66a73821b4a5`, AKE
`56/0x2c3a8ee94ddd97244a93bc48298f97d2c412f7db`, ALLO `1/0x8408d45b61f5823298f19a09b53b7339c0280489`, APR
`1/0x5a9610919f5e81183823a2be4bd1beb2b4da2a20`, ARIA `56/0x5d3a12c42e5372b2cc3264ab3cdcf660a1555238`, ARX
`56/0xd5f6ef5deabe61e6d5cdb49bfb6f156f2c1ca715`, AT `56/0x9be61a38725b265bc3eb7bfdf17afdfc9d26c130`, AVAAI
`solana/DKu9kykSfbN5LBfFXtNNDPaX35o4Fv6vJ9FKk7pZpump`, AXIS `8453/0x5be75e3b0aff5d1a042a5363ae36acb1d6d755ea`, B2
`56/0x783c3f003f172c6ac5ac700218a357d2d66ee2a2`, BAN `solana/9PR7nCP9DpcUotnDPVLUBUZKu5WAYkwrCUx9wDnSpump`, BANK
`56/0x3aee7602b612de36088f3ffed8c8f10e86ebf2bf`, BARD `1/0xf0db65d17e30a966c2ae6a21f6bba71cea6e9754`, BASED
`56/0x1d28d989f9e3ccb8b15d0cec601734514f958e4d`, BAT `1/0x0d8775f648430679a709e98d2b0cb6250d2887ef`, BEAMX
`1/0x62d0a8458ed7719fdaf978fe5929c6d342b0bfce`, BEAT `56/0xcf3232b85b43bca90e51d38cc06cc8bb8c8a3e36`, BICO
`1/0xf17e65822b568b3903685a7c9f496cf7656cc6c2`, BLESS `56/0x7c8217517ed4711fe2deccdfeffe8d906b9ae11f`, BLUAI
`56/0xed9ae3def8d6f052971bb8b6d1975ff267cf9aad`, BR `56/0xff7d6a96ae471bbcd7713af9cb1feeb16cf56b41`, BULLA
`56/0x595e21b20e78674f8a64c1566a20b2b316bc3511`, COAI `56/0x0a8d6c86e1bce73fe4d0bd531e1a567306836ea5`, COTI
`1/0xddb3422497e61e13543bea06989c0789117555c5`, COW `1/0xdef1ca1fb7fbcdc777520aa7f396b4e015f497ab`, CVX
`1/0x4e3fbd56cd56c3e72c1403e103b45db9da5b9d2b`, DODOX `1/0x43dfc4159d86f3a37a5a4b3d4580b888ad7d4ddd`, ELSA
`8453/0x29cc30f9d113b356ce408667aa6433589cecbdca`, ERA `1/0xe2ad0bf751834f2fbdc62a41014f84d67ca1de2a`, EUL
`1/0xd9fcd98c322942075a5c3860693e9f4f03aae07b`, FIGHT `solana/8f62NyJGo7He5uWeveTA2JJQf4xzf8aqxkmzxRQ3mxfU`, FLUID
`1/0x6f40d4a6237c257fff2db00fa0510deeecd303eb`, FRAX `1/0x3432b6a60d23ca0dfca7761b7ab56459d9c964d0`, GENIUS
`56/0x1f12b85aac097e43aa1555b2881e98a51090e9a6`, GIGGLE `56/0x20d6015660b3fe52e6690a889b5c51f69902ce0e`, GPS
`56/0x9a4a67721573f2c9209dfff972c52be4e3f6642e`, GRT `1/0xc944e90c64b2c07662a292be6244bdf05cda44a7`, HOME
`56/0x4bfaa776991e85e5f8b1255461cbbd216cfc714f`, HUMA `solana/HUMA1821qVDKta3u2ovmfDQeW2fSQouSKE8fkF44wvGw`, ICNT
`8453/0xe0cd4cacddcbf4f36e845407ce53e87717b6601d`, IDOL `56/0x3b4de3c7855c03bb9f50ea252cd2c9fa1125ab07`, INX
`1/0xdef1b2d939edc0e4d35806c59b3166f790175afe`, IOTX `1/0x6fb3e0a217407efff7ca062d46c26e5d60a14d69`, JASMY
`1/0x7420b4b9a0110cdc71fb720908340c03f9bc03ec`, JCT `1/0xc477b6dfd26ec2460b3b92de18837fd476ea7549`, JELLYJELLY
`solana/FeR8VBqNRSUD5NtXAj2n3j1dAHkZHfyDktKuLXD4pump`, KMNO `solana/KMNo3nJsBXfcpJTVhZcXLW7RmTwTt4GVFE7suUBo9sS`, LAB
`56/0x7ec43cf65f1663f820427c62a5780b8f2e25593a`, LPT `1/0x58b6a8a3302369daec383334672404ee733ab239`, LSK
`1/0x6033f7f88332b8db6ad452b7c6d5bb643990ae3f`, MAGIC `1/0xb0c7a3ba49c7a6eaba6cd4a96c55a1391070ac9a`, MANA
`1/0x0f5d2fb29fb7d3cfee444a200298f468908cc942`, MARSCOIN `56/0xfe189e97832da1573e4e4ff034f4ffc3a15c7777`, METIS
`1/0x9e32b13ce7f2e80a01932b42553652e053d6ed8e`, MIRA `8453/0x7aafd31a321d3627b30a8e2171264b56852187fe`, MOG
`1/0xaaee1a9723aadb7afa2810263653a34ba2c21c7a`, MUBARAK `56/0x5c85d6c6825ab4032337f11ee92a72df936b46f6`, NAORIS
`56/0x1b379a79c91a540b2bcd612b4d713f31de1b80cc`, NEIRO `1/0x812ba41e071c7b7fa4ebcfb62df5f45f6fa853ee`, O
`8453/0x182fa643e5f29d5eca75e7b9cf9336a3fe4620b2`, OKB `1/0x75231f58b43240c9718dd58b4967c5114342a86c`, OL
`1/0x1f57da732a77636d913c9a75d685b26cc85dcc3a`, ON `56/0x0e4f6209ed984b21edea43ace6e09559ed051d48`, OPG
`8453/0xfbc2051ae2265686a469421b2c5a2d5462fbf5eb`, ORCA `solana/orcaEKTdK7LKz57vaAYr9QeNsVEPfiu6QeMU1kektZE`, PARTI
`56/0x59264f02d301281f3393e1385c0aefd446eb0f00`, PEOPLE `1/0x7a58c0be72be218b41c608b7fe7c5bb630736c71`, PHA
`1/0x6c5ba91642f10282b576d91922ae6448c9d52f4e`, PIEVERSE `56/0x0e63b9c287e32a05e6b9ab8ee8df88a2760225a9`, PLUME
`1/0x4c1746a800d224393fe2470c70a35717ed4ea5f1`, PORTAL `1/0x1bbe973bef3a977fc51cbed703e8ffdefe001fed`, PROM
`1/0xfc82bb4ba86045af6f327323a46e80412b91b27d`, RAVE `8453/0x1aa8fd5bcce2231c6100d55bf8b377cff33acfc3`, RED
`1/0xc43c6bfeda065fe2c4c11765bf838789bd0bb5de`, SAPIEN `8453/0xc729777d0470f30612b1564fd96e8dd26f5814e3`, SHELL
`1/0xf2c88757f8d03634671208935974b60a2a28bdb3`, SIREN `56/0x997a58129890bbda032231a52ed1ddc845fc18e1`, SKYAI
`56/0x92aa03137385f18539301349dcfc9ebc923ffb10`, SOON `56/0xb9e1fd5a02d3a33b25a14d661414e6ed6954a721`, SPK
`1/0xc20059e0317de91738d13af027dfc4a50781b066`, SSV `1/0x9d65ff81a3c488d585bbfb0bfe3c7707c7917f54`, STAR
`solana/STARqri3xhy6Pyv1EpgdjkPDVcs9FncKcaEP6527krs`, SYN `1/0x0f2d719407fdbeff09d87557abb7232601fd9f29`, TAG
`56/0x208bf3e7da9639f1eaefa2de78c23396b0682025`, TAIKO `56/0x30c60b20c25b2810ca524810467a0c342294fc61`, TRUST
`8453/0x6cd905df2ed214b22e0d48ff17cd4200c1c6d8a3`, UB `56/0x40b8129b786d766267a7a118cf8c07e31cdb6fde`, UP
`solana/7Zhxshgt7Ft6pHFYMrHE1epWdWre7sJ1Af1GhEUnitas`, VANA `1/0x7ff7fa94b8b66ef313f7970d4eebd2cb3103a2c0`, WOO
`1/0x4691937a7508860f876c9c0a2a617e7d9e945d4b`, XAN `1/0xcedbea37c8872c4171259cdfd5255cb8923cf8e7`, XAUT
`1/0x68749665ff8d2d112fa859aa293f07a622782f38`, YFI `1/0x0bc529c00c6401aef6d220be8c6ea1667f6ad93e`, ZAMA
`1/0xa12cc123ba206d4031d1c7f6223d1c2ec249f4f3`, ZBT `8453/0xfab99fcf605fd8f4593edb70a43ba56542777777`, ZEST
`1/0xf326c8c9a691319f6330e27aa4a39f2d22c88dc5`, ZIL `56/0xb86abcb37c3a4b64f74f59301aff131a1becc787`

## From a token list (route 3)

AEON `tokens.pancakeswap.finance 0x277add739c6e0477616948357af9e79fe1ec9b80`, AIA `tokens.coingecko.com 0x53ec33cd4fa46b9eced9ca3f6db626c5ffcd55cc`,
BILL `tokens.pancakeswap.finance 0xdf24f8c21cb404b3031a450d8e049d6e39fc1fa5`, BREV `tokens.pancakeswap.finance
0x086f405146ce90135750bbec9a063a8b20a8bffb`, BTW `tokens.pancakeswap.finance 0x444045b0ee1ee319a660a5e3d604ca0ffa35acaa`, CFG `tokens.coingecko.com
0xcccccccccc33d538dbc2ee4feab0a7a1ff4e8a94`, CKB `trustwallet nervos`, CLO `tokens.pancakeswap.finance 0x81d3a238b02827f62b9f390f947d36d4a5bf89d2`,
COLLECT `tokens.pancakeswap.finance 0x4b3d30992f003c8167699735f5ab2831b2a087d3`, CT `tokens.pancakeswap.finance
0x0a092e544da31150b439a1aaa1a3a2214a867f46`, DGAI `tokens.pancakeswap.finance 0x10d4183389e99233db3cc981c43443ebd28ebd5e`, EGLD `trustwallet elrond`,
ESP `tokens.coingecko.com 0x031de51f3e8016514bd0963d0b2ab825a591db9a`, ESPORTS `tokens.pancakeswap.finance
0xf39e4b21c84e737df08e2c3b32541d856f508e48`, GRVT `tokens.pancakeswap.finance 0x46f2564e0fa8248d15125e7e54173cfbdef91be7`, H `tokens.coingecko.com
0xe76c5b78f93909d34404e9eb4c1f19e7582a5de1`, HANA `tokens.pancakeswap.finance 0x6261963ebe9ff014aad10ecc3b0238d4d04e8353`, IRYS
`tokens.pancakeswap.finance 0x91152b4ef635403efbae860edd0f8c321d7c035d`, KAIA `trustwallet klaytn`, KAVA `trustwallet kava`, LA
`tokens.pancakeswap.finance 0x389ad4bb96d0d6ee5b6ef0efaf4b7db0ba2e02a0`, LIGHT `tokens.pancakeswap.finance
0x477c2c0459004e3354ba427fa285d7c053203c0e`, LUMIA `tokens.coingecko.com 0x7f39bcdca8e0e581c1d43aaa1cb862aa1c8c2047`, MMT `tokens.coingecko.com
0xac246674dd88dd08f9c6dd0ab5e2115988bff34a`, ONE `trustwallet harmony`, OPEN `tokens.pancakeswap.finance 0xa227cc36938f0c9e09ce0e64dfab226cad739447`,
POWER `tokens.pancakeswap.finance 0x9dc44ae5be187eca9e2a67e33f27a4c91cea1223`, PREDICT `tokens.pancakeswap.finance
0x8888cef3923385c7f90ade66d09f41fb16668888`, RE `tokens.coingecko.com 0x526526528f35ac738177003b8773b402b8df8143`, SENT `tokens.coingecko.com
0x56a3ba04e95d34268a19b2a4474dc979babdaf76`, STRN `tokens.pancakeswap.finance 0x9b0189b80c7041c98ce354531e039b8f0fa7258d`, TAKE
`tokens.pancakeswap.finance 0xe747e54783ba3f77a8e5251a3cba19ebe9c0e197`, THETA `trustwallet theta`, UAI `tokens.pancakeswap.finance
0x3e5d4f8aee0d9b3082d5f6da5d6e225d17ba9ea0`, VET `trustwallet vechain`, XTZ `trustwallet tezos`, XVG `trustwallet verge`

## By market (route 1)

0G 2Z AAOI AAPL AAVE ACE ADA AERO AI AIXBT ALGO ALT AMAT AMC AMD AMZN ANIME ANSEM ANT APE APT AR ARB ARC ARK ASML ASTER ASTS ATOM AVAX AVGO AVNT AXS
AZTEC BABA BABY BANANA BB BCH BE BERA BIGTIME BIO BIRB BLUR BMNR BNB BOME BONK BOT BRENTOIL BRETT BSV BTC CAKE CAP CASHCAT CBRS CC CELO CFX CHILLGUY
CHIP CHZ COIN COMP COST CRCL CRO CRV CRWD CRWV CTR CXMT CYBER DASH DATA DELL DOGE DOGS DOOD DOT DRAM DRV DUSK DYDX DYM EDEN EDGE EIGEN ENA ENS ETC ETH
ETHFI EVAA EWY FARTCOIN FET FF FIL FLOKI FOGO FOLKS GALA GAS GEV GLW GMT GMX GOOGL GRAM GRASS GRIFFAIN HBAR HEMI HIMS HOOD HYPE HYPER IBM ICP IMX INIT
INJ INTC IO IOTA IREN JTO JUP KAITO KAS KORU LAYER LDO LINEA LINK LISTA LIT LITE LLY LRCX LTC LUNC MANTA MCD ME MEGA MELANIA MEME MERL MET META MEW
MINA MINIMAX MNT MON MOODENG MORPHO MOVE MRNA MRVL MSFT MSTR MU MUU MYX NATGAS NBIS NEAR NEO NET NFLX NIGHT NIL NMR NOK NOT NOW NVDA ONDO OP OPENAI
ORCL ORDI PANW PAXG PENDLE PENGU PEPE PIPPIN PLTR POL PONS POPCAT PRL PROVE PUMP PURR PYTH QNT QQQ RAY RDDT RENDER RESOLV REZ RIVER RKLB ROBO RSR RUNE
S SAGA SAMSUNG SAND SEI SHAZ SHIB SKHY SKHYNIX SKR SKY SMH SNDK SNOW SNX SOFTBANK SOL SOPH SOXL SOXX SPCX SPX SPY STABLE STRC STRK STX SUI SUPER SUSHI
SYRUP TAO TIA TNSR TQQQ TRB TRUMP TRX TSLA TSM TST TTWO TURBO UMA UNI UNITREE US100 US500 USAR USDC USELESS USTC USUAL VIRTUAL VVV W WCT WDC WIF WLD
WLFI WTI XAG XAI XAU XCU XLM XMR XPD XPL XPT XRP XTEN YGG ZEC ZEN ZEREBRO ZETA ZHIPU ZK ZORA ZRO
