/** `files.local` (crates/host/src/cmd/files.rs): what is on this Mac. */
export type Local = {
  folder: string;
  bots: { files: number; bytes: number };
  tests: { count: number; bytes: number };
  paper: { count: number };
  data: { markets: number; bytes: number };
  /** the order book recordings, a folder of their own */
  recordings?: { bytes: number };
  other_bytes: number;
  bytes: number;
};

/** `1 bot`, `3 bots`. */
export const many = (n: number, one: string, more = one + 's') => `${n.toLocaleString('en-US')} ${n === 1 ? one : more}`;
