// What the host says about the account (crates/host/src/cmd/account.rs): the shapes of its answers, and the one
// place a recovery key waits between two screens. The key is never put in a URL, in storage or in a log.

/** Who is signed in. `id` is the account's number (it says nothing about the key), `key_saved` when the key was kept. */
export type Acc = { id: string; name: string; created: number; key_saved: number | null };
/** `account.get`: `last` is the account that signed out here most recently; `keychain` is where the key is kept. */
export type Got = { account: Acc | null; last: { name: string } | null; keychain: 'system' | 'file' };
/** `account.local`: what is on this Mac, the same signed in or out. */
export type Local = {
  folder: string;
  bots: { files: number; bytes: number };
  tests: { count: number; bytes: number };
  paper: { count: number };
  data: { markets: number; bytes: number };
  other_bytes: number;
  bytes: number;
};

let fresh: string | null = null;
/** Hand a recovery key to the Recovery screen (right after the account is made, or after the person asked to see it). */
export function keep(key: string) { fresh = key; }
/** The key that waits, if any. */
export function peek(): string | null { return fresh; }
/** Drop it: the Recovery screen calls this when it closes. */
export function forget() { fresh = null; }

/** `1 bot`, `3 bots`. */
export const many = (n: number, one: string, more = one + 's') => `${n.toLocaleString('en-US')} ${n === 1 ? one : more}`;
/** The letter in the round badge. */
export const initial = (name: string) => (name.trim()[0] || 'A').toUpperCase();
