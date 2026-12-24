// The names a screen gives to the computer it runs on. One place, so that no screen of the Windows or the Linux build speaks
// of a Mac. The host has its own (`crate::ctx::HERE`).
const p = typeof navigator === 'undefined' ? 'Mac' : navigator.platform;
export const MAC = p.startsWith('Mac'), WIN = p.startsWith('Win');
/** "your Mac", "your computer". */
export const THING = MAC ? 'Mac' : 'computer';
export const HERE = `this ${THING}`;
export const SYSTEM = MAC ? 'macOS' : WIN ? 'Windows' : 'Linux';
/** Where a folder is opened. */
export const FILES = MAC ? 'Finder' : WIN ? 'File Explorer' : 'the file manager';
/** Where the app goes on with its window closed. */
export const TRAY = MAC ? 'menu bar' : 'system tray';
/** The key of a shortcut. */
export const MOD = MAC ? '⌘' : 'Ctrl';
